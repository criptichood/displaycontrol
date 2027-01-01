import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { APP_VERSION } from "./version";
import type {
  DiagnosticReport,
  DisplayProfile,
  DisplayTopology,
  EventEntry,
  Settings,
} from "./types";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const FALLBACK_SETTINGS: Settings = {
  open_lid_clamshell: false,
  confirm_enabled: true,
  launch_at_login: true,
  hide_to_tray_on_close: true,
  restore_on_quit: true,
  debounce_ms: 350,
  wake_settle_ms: 1500,
  restore_hotkey: "Cmd+Option+Shift+R",
  profile_hotkey: "Option+P",
};

const FALLBACK_TOPOLOGY: DisplayTopology = {
  arrange_mode: "extend",
  gpu_renderer: "AMD Radeon Pro 5500M",
  displays: [
    {
      cg_id: 1,
      persistent_uuid: "37D8832A-2D66-02CA-B9F7-8F30A301B230",
      vendor_id: 0x0610,
      model_id: 0xa04a,
      serial_number: 0,
      name: "Built-in Retina Display",
      connection: "Color LCD",
      is_builtin: true,
      is_connected: true,
      is_active: true,
      is_primary: true,
      bounds: { x: 0, y: 0, width: 1792, height: 1120 },
      native_width: 3072,
      native_height: 1920,
      refresh_hz: 60,
      hidpi: true,
      modes: [
        { logical_width: 1536, logical_height: 960, pixel_width: 3072, pixel_height: 1920, refresh_hz: 60, hidpi: true },
        { logical_width: 1792, logical_height: 1120, pixel_width: 3072, pixel_height: 1920, refresh_hz: 60, hidpi: true },
        { logical_width: 2048, logical_height: 1280, pixel_width: 3072, pixel_height: 1920, refresh_hz: 60, hidpi: true },
        { logical_width: 3072, logical_height: 1920, pixel_width: 3072, pixel_height: 1920, refresh_hz: 60, hidpi: false },
      ],
      brightness: 82,
      brightness_supported: true,
      warmth_k: 6500,
      contrast: 100,
    },
    {
      cg_id: 2,
      persistent_uuid: "A41F90C1-8B12-4E04-A123-A41F90C1C214",
      vendor_id: 0x10ac,
      model_id: 0xa036,
      serial_number: 12345,
      name: "DELL SP2309W",
      connection: "Thunderbolt / DisplayPort",
      is_builtin: false,
      is_connected: true,
      is_active: true,
      is_primary: false,
      bounds: { x: 1792, y: 0, width: 2048, height: 1152 },
      native_width: 2048,
      native_height: 1152,
      refresh_hz: 60,
      hidpi: false,
      modes: [
        { logical_width: 2048, logical_height: 1152, pixel_width: 2048, pixel_height: 1152, refresh_hz: 60, hidpi: false },
        { logical_width: 1600, logical_height: 900, pixel_width: 1600, pixel_height: 900, refresh_hz: 60, hidpi: false },
      ],
      brightness: 74,
      brightness_supported: false,
      warmth_k: 6500,
      contrast: 100,
    },
  ],
};

export async function getTopology(): Promise<DisplayTopology> {
  if (!isTauriRuntime()) return structuredClone(FALLBACK_TOPOLOGY);
  return invoke<DisplayTopology>("get_topology");
}

export async function setDisplayEnabled(
  cgId: number,
  enabled: boolean,
  source = "GUI",
): Promise<DisplayTopology> {
  if (!isTauriRuntime()) {
    throw new Error("CoreGraphics control requires the native Tauri desktop runtime.");
  }
  return invoke<DisplayTopology>("set_display_enabled", {
    cgId,
    enabled,
    source,
  });
}

export async function setPrimaryDisplay(cgId: number): Promise<DisplayTopology> {
  if (!isTauriRuntime()) {
    throw new Error("CoreGraphics control requires the native Tauri desktop runtime.");
  }
  return invoke<DisplayTopology>("set_primary_display", { cgId });
}

export async function setDisplayBrightness(
  cgId: number,
  brightness: number,
): Promise<DisplayTopology> {
  if (!isTauriRuntime()) {
    throw new Error("Brightness control requires the native Tauri desktop runtime.");
  }
  return invoke<DisplayTopology>("set_display_brightness", { cgId, brightness });
}

export async function setDisplayTone(
  cgId: number,
  warmthK: number,
  contrast: number,
): Promise<DisplayTopology> {
  if (!isTauriRuntime()) {
    throw new Error("Tone control requires the native Tauri desktop runtime.");
  }
  return invoke<DisplayTopology>("set_display_tone", { cgId, warmthK, contrast });
}

export async function restoreAllDisplays(source = "GUI"): Promise<DisplayTopology> {
  if (!isTauriRuntime()) return structuredClone(FALLBACK_TOPOLOGY);
  return invoke<DisplayTopology>("restore_all_displays", { source });
}

export async function getSettings(): Promise<Settings> {
  if (!isTauriRuntime()) return { ...FALLBACK_SETTINGS };
  return invoke<Settings>("get_settings");
}

export async function saveSettings(next: Settings): Promise<Settings> {
  if (!isTauriRuntime()) return next;
  return invoke<Settings>("save_settings", { next });
}

export async function getProfiles(): Promise<DisplayProfile[]> {
  if (!isTauriRuntime()) {
    return [
      { id: "desk-single", name: "Desk Single", description: "Disconnect built-in Retina while lid stays open; route everything to external.", trigger: "external_connected", builtin_active: false, external_active: true, prefer_external_primary: true, arrange_mode: "extend" },
      { id: "dual-studio", name: "Dual Studio", description: "Both displays active in Extended mode with Built-in Retina as primary workspace.", trigger: "manual", builtin_active: true, external_active: true, prefer_external_primary: false, arrange_mode: "extend" },
      { id: "portable", name: "Portable Built-in", description: "Built-in Retina panel only at optimal HiDPI scaling for battery life.", trigger: "external_disconnected", builtin_active: true, external_active: false, prefer_external_primary: false, arrange_mode: "extend" },
      { id: "mirror-present", name: "Mirror Presentation", description: "Mirror desktop across both displays for presenting.", trigger: "manual", builtin_active: true, external_active: true, prefer_external_primary: false, arrange_mode: "mirror" },
    ];
  }
  return invoke<DisplayProfile[]>("get_profiles");
}

export async function applyProfile(profileId: string): Promise<DisplayTopology> {
  if (!isTauriRuntime()) {
    throw new Error("Applying profiles requires the native Tauri desktop runtime.");
  }
  return invoke<DisplayTopology>("apply_profile", { profileId });
}

export async function cycleProfile(): Promise<DisplayTopology> {
  if (!isTauriRuntime()) {
    throw new Error("Cycling profiles requires the native Tauri desktop runtime.");
  }
  return invoke<DisplayTopology>("cycle_profile");
}

export async function getActiveProfileId(): Promise<string | null> {
  if (!isTauriRuntime()) return "dual-studio";
  return invoke<string | null>("get_active_profile_id");
}

export async function listenTopologyChanged(
  handler: (topo: DisplayTopology) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<DisplayTopology>("display-topology-changed", (ev) => handler(ev.payload));
}

export async function listenAutoRecovered(
  handler: (note: string) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<string>("display-auto-recovered", (ev) => handler(ev.payload));
}

export async function listenHotkeyResult(
  handler: (note: string) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<string>("display-hotkey-result", (ev) => handler(ev.payload));
}

export async function getEvents(): Promise<EventEntry[]> {
  if (!isTauriRuntime()) {
    return [
      { timestamp_secs: Math.floor(Date.now() / 1000) - 90, category: "system", source: "CoreGraphics", message: `DisplayControl v${APP_VERSION} ready`, status: "OK" },
    ];
  }
  return invoke<EventEntry[]>("get_events");
}

export async function clearEvents(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke<void>("clear_events");
}

export async function getDiagnosticReports(): Promise<DiagnosticReport[]> {
  if (!isTauriRuntime()) return [];
  return invoke<DiagnosticReport[]>("get_diagnostic_reports");
}
