import { ProfileSchematic } from "../components/Icons";
import { formatHotkey } from "../lib/format";
import type { DisplayProfile, Settings } from "../lib/types";

interface ProfilesViewProps {
  profiles: DisplayProfile[];
  settings: Settings | null;
  activeProfileId: string | null;
  onApplyProfile: (profileId: string, name: string) => void;
  onCycleProfile: () => void;
  onUpdateSettings: (patch: Partial<Settings>) => void;
}

export function ProfilesView({
  profiles,
  settings,
  activeProfileId,
  onApplyProfile,
  onCycleProfile,
  onUpdateSettings,
}: ProfilesViewProps) {
  const cycleShortcut = formatHotkey(settings?.profile_hotkey ?? "");
  return (
    <>
      <div className="view-toolbar">
        <div>
          <h2 className="card-title-caps">Switching Profiles</h2>
          <p className="card-sub">
            Cycle layouts with {cycleShortcut} — works globally while DisplayControl is running.
          </p>
        </div>
        <button className="btn btn-cyber-primary" onClick={onCycleProfile}>
          Next Profile <kbd>{cycleShortcut}</kbd>
        </button>
      </div>

      <div className="profiles-grid">
        {profiles.map((p) => {
          const tone =
            p.id === "desk-single"
              ? "blue"
              : p.id === "dual-studio"
                ? "cyan"
                : p.id === "portable"
                  ? "amber"
                  : "violet";
          return (
            <div
              key={p.id}
              className={`card profile-card tone-${tone} ${activeProfileId === p.id ? "active" : ""}`}
            >
              <div className="profile-top">
                <h3 className="card-title">{p.name}</h3>
                <span className="pill cyan">{p.trigger.replace("_", " ").toUpperCase()}</span>
              </div>
              <div className="profile-body">
                <div className="profile-schematic">
                  <ProfileSchematic id={p.id} />
                </div>
                <p className="profile-desc">{p.description}</p>
              </div>
              <div className="profile-foot">
                <span className="mono">
                  {p.builtin_active ? "Built-in ON" : "Built-in OFF"} ·{" "}
                  {p.external_active ? "Ext ON" : "Ext OFF"}
                </span>
                <button
                  className="btn btn-xs btn-cyber-primary"
                  onClick={() => onApplyProfile(p.id, p.name)}
                >
                  Apply Profile
                </button>
              </div>
            </div>
          );
        })}
      </div>

      {settings && (
        <>
          <div className="section-header">
            <div>
              <h2 className="card-title-caps">Automatic Connect and Disconnect Rules</h2>
              <p className="card-sub">
                Triggered by the debounced{" "}
                <span className="mono">CGDisplayRegisterReconfigurationCallback</span> watcher.
              </p>
            </div>
            <span className="pill cyan">Policy Engine v3.0</span>
          </div>
          <div className="rules-grid">
            <label className="rule-card card">
              <div className="rule-body">
                <span className="row-title">Open-Lid Clamshell Mode</span>
                <span className="row-desc">
                  Auto-apply Desk Single when an external display is connected.
                </span>
              </div>
              <input
                type="checkbox"
                className="switch"
                checked={settings.open_lid_clamshell}
                onChange={(e) => onUpdateSettings({ open_lid_clamshell: e.target.checked })}
              />
            </label>
            <label className="rule-card card rule-armed">
              <div className="rule-body">
                <span className="row-title">Auto-Restore Built-in on Disconnect</span>
                <span className="row-desc">
                  Mandatory fail-safe rule if zero external displays remain active.
                </span>
              </div>
              <input type="checkbox" className="switch switch-green" checked disabled />
            </label>
          </div>
          <div className="telemetry-footer mono">
            Debounce: {settings.debounce_ms}ms // Event Hook:
            CGDisplayRegisterReconfigurationCallback // System Hook: Active
          </div>
        </>
      )}
    </>
  );
}
