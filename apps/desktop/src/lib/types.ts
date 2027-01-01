export interface DisplayBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface DisplayMode {
  logical_width: number;
  logical_height: number;
  pixel_width: number;
  pixel_height: number;
  refresh_hz: number;
  hidpi: boolean;
}

export interface DisplayInfo {
  cg_id: number;
  persistent_uuid: string;
  vendor_id: number;
  model_id: number;
  serial_number: number;
  name: string;
  connection: string;
  is_builtin: boolean;
  is_connected: boolean;
  is_active: boolean;
  is_primary: boolean;
  bounds: DisplayBounds;
  native_width: number;
  native_height: number;
  refresh_hz: number;
  hidpi: boolean;
  modes: DisplayMode[];
  brightness: number;
  brightness_supported: boolean;
  warmth_k: number;
  contrast: number;
}

export type ArrangeMode = "extend" | "mirror";

export interface DisplayTopology {
  displays: DisplayInfo[];
  arrange_mode: ArrangeMode;
  gpu_renderer: string;
}

export interface DisplayProfile {
  id: string;
  name: string;
  description: string;
  trigger: "manual" | "external_connected" | "external_disconnected";
  builtin_active: boolean;
  external_active: boolean;
  prefer_external_primary: boolean;
  arrange_mode: ArrangeMode;
}

export interface Settings {
  open_lid_clamshell: boolean;
  confirm_enabled: boolean;
  launch_at_login: boolean;
  hide_to_tray_on_close: boolean;
  restore_on_quit: boolean;
  debounce_ms: number;
  wake_settle_ms: number;
  restore_hotkey: string;
  profile_hotkey: string;
}

export interface EventEntry {
  timestamp_secs: number;
  category: "switch" | "safety" | "profile" | "cli" | "system";
  source: string;
  message: string;
  status: string;
}

export interface DiagnosticReport {
  name: string;
  modified_secs: number;
  summary: string;
}

export type ViewId =
  | "displays"
  | "profiles"
  | "improve"
  | "safety"
  | "activity"
  | "settings";
