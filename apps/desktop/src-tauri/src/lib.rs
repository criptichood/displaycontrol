use displaycontrol_core::{
    default_data_dir, default_profiles, read_json_or_default, write_json_atomic, AppState,
    DisplayProfile, DisplayTopology, EventCategory, EventEntry, EventLog, Settings,
};
use displaycontrol_display::{default_backend, DisplayBackend};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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
        st.known_displays.retain(|k| !k.is_virtual_placeholder());

        // Remember every real connected monitor, deduplicating built-in by is_builtin
        // and externals by persistent_uuid or fallback_key().
        for live in live_topo
            .displays
            .iter()
            .filter(|d| !d.is_virtual_placeholder())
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
        merged.displays.retain(|d| !d.is_virtual_placeholder());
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
            if let Ok(topo) = self.backend.topology() {
                self.persist_topology_state(&topo, None);
            }
        }
    }
}

#[tauri::command]
fn get_topology(state: State<'_, AppRuntime>) -> Result<DisplayTopology, String> {
    let topo = state.backend.topology().map_err(|e| e.to_string())?;
    Ok(state.merge_and_persist_topology(&topo, None))
}

#[tauri::command]
fn set_display_enabled(
    state: State<'_, AppRuntime>,
    cg_id: u32,
    enabled: bool,
    source: Option<String>,
) -> Result<DisplayTopology, String> {
    state
        .backend
        .set_display_enabled(cg_id, enabled)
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
    let topo = state.backend.topology().map_err(|e| e.to_string())?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
fn set_primary_display(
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
    let topo = state.backend.topology().map_err(|e| e.to_string())?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
fn apply_profile(
    state: State<'_, AppRuntime>,
    profile_id: String,
) -> Result<DisplayTopology, String> {
    let profile = default_profiles()
        .into_iter()
        .find(|p| p.id == profile_id)
        .ok_or_else(|| format!("profile not found: {profile_id}"))?;
    let current = state.backend.topology().map_err(|e| e.to_string())?;
    let builtin_id = current.builtin().map(|d| d.cg_id);
    let ext_id = current.external().map(|d| d.cg_id);

    if profile.external_active && ext_id.is_none() {
        return Err("External display is not connected for this profile.".to_string());
    }

    // Enable required displays FIRST so the Never-Blind guard never rejects a valid transition.
    if profile.builtin_active {
        if let Some(id) = builtin_id {
            let _ = state.backend.set_display_enabled(id, true);
        }
    }
    if profile.external_active {
        if let Some(id) = ext_id {
            let _ = state.backend.set_display_enabled(id, true);
        }
    }
    if profile.prefer_external_primary {
        if let Some(id) = ext_id {
            let _ = state.backend.set_primary(id);
        }
    } else if let Some(id) = builtin_id {
        let _ = state.backend.set_primary(id);
    }
    if !profile.builtin_active {
        if let Some(id) = builtin_id {
            state
                .backend
                .set_display_enabled(id, false)
                .map_err(|e| e.to_string())?;
        }
    }
    if !profile.external_active {
        if let Some(id) = ext_id {
            state
                .backend
                .set_display_enabled(id, false)
                .map_err(|e| e.to_string())?;
        }
    }

    let _ = state.event_log.append(&EventEntry::now(
        EventCategory::Profile,
        "GUI",
        format!("Applied profile {}", profile.name),
        "APPLIED",
    ));
    let topo = state.backend.topology().map_err(|e| e.to_string())?;
    state.persist_topology_state(&topo, Some(profile.id));
    Ok(topo)
}

#[tauri::command]
fn restore_all_displays(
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
    let topo = state.backend.topology().map_err(|e| e.to_string())?;
    state.persist_topology_state(&topo, None);
    Ok(topo)
}

#[tauri::command]
fn get_settings(state: State<'_, AppRuntime>) -> Settings {
    state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn save_settings(state: State<'_, AppRuntime>, next: Settings) -> Result<Settings, String> {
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
fn get_profiles() -> Vec<DisplayProfile> {
    default_profiles()
}

#[tauri::command]
fn get_events(state: State<'_, AppRuntime>) -> Vec<EventEntry> {
    state.event_log.read_all()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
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
                            let _ = state.backend.restore_all();
                        }
                    }
                    "quit" => {
                        if let Some(state) = app.try_state::<AppRuntime>() {
                            state.restore_if_configured();
                        }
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
                                let _ = state.event_log.append(&EventEntry::now(
                                    EventCategory::Safety,
                                    "Watcher",
                                    note.clone(),
                                    "RECOVERED",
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
                        "Live topology watchdog armed (750 ms poll + display-sleep guard)",
                        "ARMED",
                    ));
                    *state.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_topology,
            set_display_enabled,
            set_primary_display,
            apply_profile,
            restore_all_displays,
            get_settings,
            save_settings,
            get_profiles,
            get_events,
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
                state.restore_if_configured();
                #[cfg(target_os = "macos")]
                if let Some(handle) = state
                    .watcher
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                {
                    handle.stop();
                }
            }
        }
        _ => {}
    });
}
