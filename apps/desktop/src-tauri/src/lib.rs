use displaycontrol_core::{
    default_data_dir, default_profiles, read_json_or_default, write_json_atomic, AppState,
    DisplayProfile, DisplayTopology, EventCategory, EventEntry, EventLog, Settings,
};
use displaycontrol_display::{default_backend, ConfigScope, DisplayBackend};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "macos")]
mod launch_agent {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;

    const LABEL: &str = "com.displaycontrol.desktop";

    fn plist_path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("LaunchAgents")
                .join(format!("{LABEL}.plist")),
        )
    }

    fn uid() -> u32 {
        extern "C" {
            fn getuid() -> u32;
        }
        unsafe { getuid() }
    }

    fn xml_escape(input: &str) -> String {
        let mut out = String::with_capacity(input.len());
        for ch in input.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                other => out.push(other),
            }
        }
        out
    }

    pub fn apply(enabled: bool) -> Result<(), String> {
        let path = plist_path().ok_or_else(|| "HOME is not set".to_string())?;

        if !enabled {
            if path.exists() {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
            let running_as_agent = std::env::var("XPC_SERVICE_NAME")
                .map(|v| v == LABEL)
                .unwrap_or(false);
            if !running_as_agent {
                let service = format!("gui/{}/{LABEL}", uid());
                let _ = Command::new("launchctl")
                    .args(["bootout", &service])
                    .output();
            }
            return Ok(());
        }

        let exe = std::env::current_exe()
            .map_err(|e| format!("Could not resolve app executable: {e}"))?;
        let exe_xml = xml_escape(&exe.to_string_lossy());
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
\t<key>Label</key>\n\
\t<string>{LABEL}</string>\n\
\t<key>ProgramArguments</key>\n\
\t<array>\n\
\t\t<string>{exe_xml}</string>\n\
\t</array>\n\
\t<key>RunAtLoad</key>\n\
\t<true/>\n\
\t<key>KeepAlive</key>\n\
\t<false/>\n\
\t<key>ProcessType</key>\n\
\t<string>Interactive</string>\n\
\t<key>LimitLoadToSessionType</key>\n\
\t<string>Aqua</string>\n\
</dict>\n\
</plist>\n"
        );

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Avoid rewriting an identical LaunchAgent on every login; touching it
        // triggers macOS's "can run in the background" notification.
        let unchanged = fs::read_to_string(&path)
            .map(|existing| existing == plist)
            .unwrap_or(false);
        if !unchanged {
            fs::write(&path, plist).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    Emitter, Manager, RunEvent, State, WindowEvent,
};

struct AppRuntime {
    backend: Box<dyn DisplayBackend>,
    settings_path: PathBuf,
    state_path: PathBuf,
    settings: Arc<Mutex<Settings>>,
    app_state: Mutex<AppState>,
    event_log: EventLog,
    #[cfg(target_os = "macos")]
    watcher: Mutex<Option<displaycontrol_display::macos::DisplayWatcherHandle>>,
}

fn read_topology(state: &AppRuntime) -> Result<DisplayTopology, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = state;
        Ok(displaycontrol_display::fresh_snapshot().topology)
    }
    #[cfg(not(target_os = "macos"))]
    {
        state.backend.topology().map_err(|e| e.to_string())
    }
}

impl AppRuntime {
    fn new() -> Self {
        let dir = default_data_dir();
        let settings_path = dir.join("settings.json");
        let state_path = dir.join("state.json");
        let settings: Settings = read_json_or_default(&settings_path);
        let app_state: AppState = read_json_or_default(&state_path);
        let event_log = EventLog::new(dir.join("events.jsonl"), 200);
        let _ = event_log.append(&EventEntry::now(
            EventCategory::System,
            "App",
            "DisplayControl Pro v3.0 runtime initialized",
            "OK",
        ));
        Self {
            backend: default_backend(),
            settings_path,
            state_path,
            settings: Arc::new(Mutex::new(settings)),
            app_state: Mutex::new(app_state),
            event_log,
            #[cfg(target_os = "macos")]
            watcher: Mutex::new(None),
        }
    }

    fn merge_and_persist_topology(
        &self,
        live_topo: &DisplayTopology,
        active_profile_id: Option<String>,
    ) -> DisplayTopology {
        let mut st = self.app_state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(builtin) = live_topo.builtin() {
            st.last_builtin_uuid = Some(builtin.persistent_uuid.clone());
            st.last_builtin_cg_id = Some(builtin.cg_id);
            #[cfg(target_os = "macos")]
            displaycontrol_display::macos::remember_builtin_display_id(builtin.cg_id);
        }
        st.disabled_display_uuids = live_topo
            .displays
            .iter()
            .filter(|d| d.is_connected && !d.is_active)
            .map(|d| d.persistent_uuid.clone())
            .collect();
        if let Some(pid) = active_profile_id {
            st.active_profile_id = Some(pid);
        }

        // Purge any previously saved macOS virtual/placeholder displays ("unkn"/"virt")
        // and prevent duplicate built-in entries.
        st.known_displays
            .retain(|k| !k.is_virtual_placeholder() && !k.is_phantom());

        // Remember every real connected monitor, deduplicating built-in by is_builtin
        // and externals by persistent_uuid or fallback_key().
        for live in live_topo
            .displays
            .iter()
            .filter(|d| !d.is_virtual_placeholder() && !d.is_phantom())
        {
            let key = live.fallback_key();
            if let Some(existing) = st.known_displays.iter_mut().find(|k| {
                (live.is_builtin && k.is_builtin)
                    || (!live.is_builtin
                        && !k.is_builtin
                        && (k.persistent_uuid == live.persistent_uuid || k.fallback_key() == key))
            }) {
                *existing = live.clone();
            } else {
                st.known_displays.push(live.clone());
            }
        }

        let mut merged = live_topo.clone();
        merged
            .displays
            .retain(|d| !d.is_virtual_placeholder() && !d.is_phantom());
        for known in &st.known_displays {
            if known.is_builtin {
                // Built-in panel is never shown as a duplicate "DISCONNECTED" card.
                continue;
            }
            let key = known.fallback_key();
            if !merged.displays.iter().any(|d| {
                !d.is_builtin && (d.persistent_uuid == known.persistent_uuid || d.fallback_key() == key)
            }) {
                let mut offline = known.clone();
                offline.is_connected = false;
                offline.is_active = false;
                offline.is_asleep = false;
                offline.is_primary = false;
                merged.displays.push(offline);
            }
        }

        let _ = write_json_atomic(&self.state_path, &*st);
        merged
    }

    fn persist_topology_state(&self, topo: &DisplayTopology, active_profile_id: Option<String>) {
        let _ = self.merge_and_persist_topology(topo, active_profile_id);
    }

    fn restore_if_configured(&self) {
        let restore = self
            .settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .restore_on_quit;
        if restore {
            let _ = self.backend.restore_all();
            if let Ok(topo) = read_topology(self) {
                self.persist_topology_state(&topo, None);
            }
        }
        // Software gamma/warmth overrides should never survive app shutdown,
        // even when restore_on_quit is disabled.
        let _ = self.backend.reset_tone_overrides();
    }
}

#[tauri::command]
async fn get_topology(state: State<'_, AppRuntime>) -> Result<DisplayTopology, String> {
    let topo = read_topology(&state)?;
    Ok(state.merge_and_persist_topology(&topo, None))
}

#[tauri::command]
async fn set_display_enabled(
    state: State<'_, AppRuntime>,
    cg_id: u32,
    enabled: bool,
    source: Option<String>,
) -> Result<DisplayTopology, String> {
    let scope = if enabled {
        ConfigScope::Session
    } else {
        ConfigScope::AppOnly
    };
    state
        .backend
        .set_display_enabled_scoped(cg_id, enabled, scope)
        .map_err(|e| e.to_string())?;
    let src = source.unwrap_or_else(|| "GUI".to_string());
    let _ = state.event_log.append(&EventEntry::now(
        EventCategory::Switch,
        src,
        format!(
            "Turned {} display #{}",
            if enabled { "ON" } else { "OFF" },
            cg_id
        ),
        if enabled { "ACTIVE" } else { "OFF" },
    ));
    let topo = read_topology(&state)?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
async fn set_display_brightness(
    state: State<'_, AppRuntime>,
    cg_id: u32,
    brightness: u8,
) -> Result<DisplayTopology, String> {
    state
        .backend
        .set_brightness(cg_id, brightness)
        .map_err(|e| e.to_string())?;
    let topo = read_topology(&state)?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
async fn set_display_tone(
    state: State<'_, AppRuntime>,
    cg_id: u32,
    warmth_k: u16,
    contrast: u8,
) -> Result<DisplayTopology, String> {
    state
        .backend
        .set_tone(cg_id, warmth_k, contrast)
        .map_err(|e| e.to_string())?;
    let topo = read_topology(&state)?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
async fn set_primary_display(
    state: State<'_, AppRuntime>,
    cg_id: u32,
) -> Result<DisplayTopology, String> {
    state
        .backend
        .set_primary(cg_id)
        .map_err(|e| e.to_string())?;
    let _ = state.event_log.append(&EventEntry::now(
        EventCategory::Switch,
        "GUI",
        format!("Promoted display #{} to primary", cg_id),
        "PRIMARY",
    ));
    let topo = read_topology(&state)?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
async fn apply_profile(
    state: State<'_, AppRuntime>,
    profile_id: String,
) -> Result<DisplayTopology, String> {
    let profile = default_profiles()
        .into_iter()
        .find(|p| p.id == profile_id)
        .ok_or_else(|| format!("profile not found: {profile_id}"))?;
    let current = read_topology(&state)?;
    let builtin_id = current.builtin().map(|d| d.cg_id);
    let ext_id = current.external().map(|d| d.cg_id);

    if profile.external_active && ext_id.is_none() {
        return Err("External display is not connected for this profile.".to_string());
    }

    // Diff the desired final state and commit everything in ONE transaction,
    // skipping no-op toggles so we never churn WindowServer unnecessarily.
    let builtin = current.builtin().cloned();
    let external = current.external().cloned();
    let mut changes: Vec<(u32, bool)> = Vec::new();
    if let Some(disp) = &builtin {
        if disp.is_active != profile.builtin_active {
            changes.push((disp.cg_id, profile.builtin_active));
        }
    }
    if let Some(disp) = &external {
        if disp.is_active != profile.external_active {
            changes.push((disp.cg_id, profile.external_active));
        }
    }

    let desired_primary = if profile.external_active && profile.prefer_external_primary {
        ext_id
    } else if profile.builtin_active {
        builtin_id
    } else if profile.external_active {
        ext_id
    } else {
        None
    };
    let current_primary = current
        .displays
        .iter()
        .find(|d| d.is_primary && d.is_active)
        .map(|d| d.cg_id);
    let primary_is_still_active_after = desired_primary
        .map(|pid| {
            let will_be_active = current
                .displays
                .iter()
                .find(|d| d.cg_id == pid)
                .map(|d| {
                    changes
                        .iter()
                        .find(|(id, _)| *id == pid)
                        .map(|(_, enabled)| *enabled)
                        .unwrap_or(d.is_active)
                })
                .unwrap_or(false);
            current_primary == Some(pid) && will_be_active
        })
        .unwrap_or(false);
    let primary_change = if desired_primary.is_some() && !primary_is_still_active_after {
        desired_primary
    } else {
        None
    };

    if !changes.is_empty() || primary_change.is_some() {
        state
            .backend
            .apply_display_changes(&changes, primary_change)
            .map_err(|e| e.to_string())?;
    }

    let _ = state.event_log.append(&EventEntry::now(
        EventCategory::Profile,
        "GUI",
        format!("Applied profile {}", profile.name),
        "APPLIED",
    ));
    let topo = read_topology(&state)?;
    state.persist_topology_state(&topo, Some(profile.id));
    Ok(topo)
}

#[tauri::command]
async fn restore_all_displays(
    state: State<'_, AppRuntime>,
    source: Option<String>,
) -> Result<DisplayTopology, String> {
    state.backend.restore_all().map_err(|e| e.to_string())?;
    let src = source.unwrap_or_else(|| "GUI".to_string());
    let _ = state.event_log.append(&EventEntry::now(
        EventCategory::Safety,
        src,
        "Restored all connected displays and reset gamma overrides",
        "RESTORED",
    ));
    let topo = read_topology(&state)?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
async fn get_settings(state: State<'_, AppRuntime>) -> Result<Settings, String> {
    Ok(state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone())
}

#[tauri::command]
async fn save_settings(state: State<'_, AppRuntime>, next: Settings) -> Result<Settings, String> {
    #[cfg(target_os = "macos")]
    {
        let launch_changed = {
            let current = state.settings.lock().unwrap_or_else(|e| e.into_inner());
            current.launch_at_login != next.launch_at_login
        };
        if launch_changed {
            launch_agent::apply(next.launch_at_login)?;
        }
    }
    write_json_atomic(&state.settings_path, &next).map_err(|e| e.to_string())?;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
    let _ = state.event_log.append(&EventEntry::now(
        EventCategory::System,
        "Settings",
        "Saved preferences atomically to settings.json",
        "SAVED",
    ));
    Ok(next)
}

#[tauri::command]
async fn get_profiles() -> Vec<DisplayProfile> {
    default_profiles()
}

#[tauri::command]
async fn get_events(state: State<'_, AppRuntime>) -> Result<Vec<EventEntry>, String> {
    Ok(state.event_log.read_all())
}

#[tauri::command]
async fn clear_events(state: State<'_, AppRuntime>) -> Result<(), String> {
    state.event_log.clear().map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct DiagnosticReport {
    name: String,
    modified_secs: u64,
    summary: String,
}

#[tauri::command]
async fn get_diagnostic_reports() -> Result<Vec<DiagnosticReport>, String> {
    use std::io::Read;
    use std::time::UNIX_EPOCH;

    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("Library/Logs/DiagnosticReports"));
    }
    dirs.push(PathBuf::from("/Library/Logs/DiagnosticReports"));

    let mut reports: Vec<DiagnosticReport> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let relevant = name.starts_with("displaycontrol-app")
                || name.starts_with("WindowServer");
            if !relevant {
                continue;
            }
            if !(name.ends_with(".ips") || name.ends_with(".hang") || name.ends_with(".spin")) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified_secs = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let summary = std::fs::File::open(entry.path())
                .ok()
                .map(|mut file| {
                    let mut buf = vec![0u8; 128 * 1024];
                    let read = file.read(&mut buf).unwrap_or(0);
                    let text = String::from_utf8_lossy(&buf[..read]);
                    let mut summary = String::new();
                    if let Some(first) = text.lines().next() {
                        if let Ok(header) = serde_json::from_str::<serde_json::Value>(first) {
                            let app = header
                                .get("app_name")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&name);
                            let ts = header
                                .get("timestamp")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            summary.push_str(&format!("{app} {ts}"));
                        }
                    }
                    if text.contains("abort_for_bad_display_update") {
                        summary.push_str(" — WindowServer abort_for_bad_display_update");
                    } else if text.contains("EXC_CRASH") || text.contains("SIGABRT") {
                        summary.push_str(" — crash");
                    } else if name.ends_with(".hang") {
                        summary.push_str(" — hang report");
                    }
                    if summary.trim().is_empty() {
                        summary = text.chars().take(240).collect();
                    }
                    summary.trim().to_string()
                })
                .unwrap_or_default();
            reports.push(DiagnosticReport {
                name,
                modified_secs,
                summary,
            });
        }
    }
    reports.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
    reports.truncate(10);
    Ok(reports)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "macos")]
    let _instance_lock = match displaycontrol_display::macos::acquire_app_instance_lock() {
        Some(lock) => lock,
        None => {
            eprintln!("DisplayControl is already running.");
            return;
        }
    };

    let runtime = AppRuntime::new();

    let app = tauri::Builder::default()
        .manage(runtime)
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let hide = window
                    .app_handle()
                    .try_state::<AppRuntime>()
                    .map(|s| {
                        s.settings
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .hide_to_tray_on_close
                    })
                    .unwrap_or(true);
                if hide {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let show_item =
                MenuItem::with_id(app, "show", "Open DisplayControl", true, None::<&str>)?;
            let restore_item =
                MenuItem::with_id(app, "restore_all", "Restore All Displays", true, None::<&str>)?;
            let quit_item =
                MenuItem::with_id(app, "quit", "Quit DisplayControl", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &restore_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("DisplayControl Pro v3.0")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "restore_all" => {
                        if let Some(state) = app.try_state::<AppRuntime>() {
                            if state.backend.restore_all().is_ok() {
                                if let Ok(topo) = read_topology(&state) {
                                    state.persist_topology_state(&topo, None);
                                }
                                let _ = state.event_log.append(&EventEntry::now(
                                    EventCategory::Safety,
                                    "Tray",
                                    "Restored all connected displays",
                                    "RESTORED",
                                ));
                            }
                        }
                    }
                    "quit" => {
                        // Restore and watcher shutdown happen once in RunEvent::Exit.
                        app.exit(0);
                    }
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            #[cfg(target_os = "macos")]
            {
                // Seed the emergency built-in ID from persisted state before the
                // watcher starts, in case macOS currently hides the disabled slot.
                if let Some(state) = app.try_state::<AppRuntime>() {
                    let remembered = {
                        let st = state
                            .app_state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        for display in &st.known_displays {
                            displaycontrol_display::macos::remember_display_id(display.cg_id);
                        }
                        st.last_builtin_cg_id.or_else(|| {
                            st.known_displays
                                .iter()
                                .find(|d| d.is_builtin)
                                .map(|d| d.cg_id)
                        })
                    };
                    if let Some(id) = remembered {
                        displaycontrol_display::macos::remember_builtin_display_id(id);
                    }
                }
                let app_handle = app.handle().clone();
                let settings_arc = app
                    .try_state::<AppRuntime>()
                    .map(|s| Arc::clone(&s.settings))
                    .unwrap_or_else(|| Arc::new(Mutex::new(Settings::default())));
                let handle = displaycontrol_display::macos::start_topology_watcher(
                    settings_arc,
                    Arc::new(move |topo, recovery_note| {
                        let merged = if let Some(state) = app_handle.try_state::<AppRuntime>() {
                            if let Some(note) = &recovery_note {
                                let status = if note.starts_with("ERROR") {
                                    "ERROR"
                                } else {
                                    "RECOVERED"
                                };
                                let _ = state.event_log.append(&EventEntry::now(
                                    EventCategory::Safety,
                                    "Watcher",
                                    note.clone(),
                                    status,
                                ));
                            }
                            state.merge_and_persist_topology(&topo, None)
                        } else {
                            topo
                        };
                        let _ = app_handle.emit("display-topology-changed", &merged);
                        if let Some(note) = recovery_note {
                            let _ = app_handle.emit("display-auto-recovered", note);
                        }
                    }),
                );
                if let Some(state) = app.try_state::<AppRuntime>() {
                    let _ = state.event_log.append(&EventEntry::now(
                        EventCategory::System,
                        "Watcher",
                        "Live topology watchdog armed (300 ms poll + emergency restore + sleep/wake guard)",
                        "ARMED",
                    ));
                    *state.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
                }
            }

            #[cfg(target_os = "macos")]
            {
                let launch_enabled = app
                    .try_state::<AppRuntime>()
                    .map(|s| {
                        s.settings
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .launch_at_login
                    })
                    .unwrap_or(false);
                if let Err(err) = launch_agent::apply(launch_enabled) {
                    eprintln!("Failed to sync launch at login: {err}");
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_topology,
            set_display_enabled,
            set_display_brightness,
            set_display_tone,
            set_primary_display,
            apply_profile,
            restore_all_displays,
            get_settings,
            save_settings,
            get_profiles,
            get_events,
            clear_events,
            get_diagnostic_reports,
        ])
        .build(tauri::generate_context!())
        .expect("error while building DisplayControl");

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            if let Some(win) = app_handle.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        }
        RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<AppRuntime>() {
                // Stop the watcher FIRST so it cannot react to our own restore.
                #[cfg(target_os = "macos")]
                if let Some(handle) = state
                    .watcher
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                {
                    handle.stop();
                }
                state.restore_if_configured();
            }
        }
        _ => {}
    });
}
