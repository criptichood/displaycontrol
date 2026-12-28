import { formatMillions } from "../lib/format";
import type { ViewId } from "../lib/types";

const VIEW_TITLES: Record<ViewId, string> = {
  displays: "Displays",
  profiles: "Profiles",
  improve: "Resolution & Brightness",
  safety: "Safety Guard",
  activity: "Activity Log",
  settings: "Settings",
};

const VIEW_META: Record<ViewId, string> = {
  displays: "Workspace and Arrangement // Matrix Mode v3.0",
  profiles: "One-Click Presets // Policy Engine v3.0",
  improve: "Scaling, Refresh and Tone // Panel Tuner v3.0",
  safety: "Protection and Recovery // Watchdog v3.0",
  activity: "Events and Diagnostics // Telemetry Engine v3.0",
  settings: "Preferences and CLI // Core v3.0",
};

interface TopBarProps {
  view: ViewId;
  activeCount: number;
  totalPixels: number;
  onToggleTray: () => void;
  onRestoreAll: () => void;
}

export function TopBar({
  view,
  activeCount,
  totalPixels,
  onToggleTray,
  onRestoreAll,
}: TopBarProps) {
  return (
    <header className="topbar">
      <div className="topbar-left">
        <h1 className="page-title">{VIEW_TITLES[view]}</h1>
        <span className="header-meta">{VIEW_META[view]}</span>
      </div>
      <div className="topbar-right">
        <div className="telemetry-chip mono">
          <span>
            [ {activeCount} ACTIVE · {formatMillions(totalPixels).toUpperCase()} ]
          </span>
        </div>
        <button className="btn btn-hud" onClick={onToggleTray}>
          TRAY CONTROL
        </button>
        <button className="btn btn-hud-danger" onClick={onRestoreAll}>
          RESTORE ALL
        </button>
      </div>
    </header>
  );
}
