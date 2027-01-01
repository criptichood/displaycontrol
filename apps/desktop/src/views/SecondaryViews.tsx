import { useEffect, useMemo, useState } from "react";
import { getDiagnosticReports } from "../lib/api";
import { formatHotkey, formatTimestamp } from "../lib/format";
import { APP_VERSION } from "../lib/version";
import type { DiagnosticReport, EventEntry, Settings } from "../lib/types";

export function SafetyView({
  settings,
  onUpdateSettings,
}: {
  settings: Settings;
  onUpdateSettings: (patch: Partial<Settings>) => void;
}) {
  return (
    <div className="safety-grid">
      <div className="card">
        <h3 className="card-title">Safety Invariants</h3>
        <div className="invariant-list">
          <div className="invariant-row highlight">
            <span className="status-dot cyan" />
            <div>
              <span className="row-title">Never-Blind Pre-Flight Guard</span>
              <span className="row-desc">Blocks disabling the last active display.</span>
            </div>
            <span className="pill green">Locked ON</span>
          </div>
          <div className="invariant-row">
            <span className="status-dot amber" />
            <div>
              <span className="row-title">External-Disconnect Auto-Fallback</span>
              <span className="row-desc">Restores internal Retina panel automatically.</span>
            </div>
            <span className="pill amber">Armed</span>
          </div>
          <div className="invariant-row">
            <span className="status-dot cyan" />
            <div>
              <span className="row-title">Profile Cycle Shortcut</span>
              <span className="row-desc">Global hotkey cycles profiles from any app, hidden window, or wake state.</span>
            </div>
            <kbd>{formatHotkey(settings.profile_hotkey)}</kbd>
          </div>
          <div className="invariant-row">
            <span className="status-dot neutral" />
            <div>
              <span className="row-title">Emergency Restore Shortcut</span>
              <span className="row-desc">Global hotkey re-enables all online displays.</span>
            </div>
            <kbd>{formatHotkey(settings.restore_hotkey)}</kbd>
          </div>
        </div>
      </div>
      <div className="card">
        <h3 className="card-title">Recovery Controls</h3>
        <div className="control-stack">
          <label className="toggle-row">
            <div>
              <span className="row-title">Confirm Before Turning Off Display</span>
              <span className="row-desc">Ask first; the display is only disabled after you confirm.</span>
            </div>
            <input
              type="checkbox"
              className="switch switch-green"
              checked={settings.confirm_enabled}
              onChange={(e) => onUpdateSettings({ confirm_enabled: e.target.checked })}
            />
          </label>
        </div>
      </div>
    </div>
  );
}

export function ActivityView({
  events,
  onClearEvents,
}: {
  events: EventEntry[];
  onClearEvents: () => void;
}) {
  const [filter, setFilter] = useState("all");
  const [search, setSearch] = useState("");
  const [diagnostics, setDiagnostics] = useState<DiagnosticReport[]>([]);

  useEffect(() => {
    let cancelled = false;
    void getDiagnosticReports()
      .then((items) => {
        if (!cancelled) setDiagnostics(items);
      })
      .catch(() => {
        if (!cancelled) setDiagnostics([]);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const refreshDiagnostics = () => {
    void getDiagnosticReports()
      .then(setDiagnostics)
      .catch(() => setDiagnostics([]));
  };

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return events.filter((ev) => {
      const catOk = filter === "all" || ev.category === filter;
      const qOk =
        !q ||
        ev.message.toLowerCase().includes(q) ||
        ev.source.toLowerCase().includes(q) ||
        ev.status.toLowerCase().includes(q);
      return catOk && qOk;
    });
  }, [events, filter, search]);

  return (
    <>
      <div className="view-toolbar">
        <div className="filter-pills">
          {["all", "switch", "safety", "profile", "cli", "system"].map((cat) => (
            <button
              key={cat}
              className={`filter-pill ${filter === cat ? "active" : ""}`}
              onClick={() => setFilter(cat)}
            >
              {cat[0].toUpperCase() + cat.slice(1)}
            </button>
          ))}
        </div>
        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
          <input
            type="search"
            className="search-input"
            placeholder="Filter events…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <button className="btn btn-xs btn-hud-danger" onClick={onClearEvents}>
            Clear Activity Log
          </button>
        </div>
      </div>
      <div className="card table-card">
        <table className="log-table">
          <thead>
            <tr>
              <th>Time</th>
              <th>Category</th>
              <th>Source</th>
              <th>Event</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {filtered.length === 0 && (
              <tr>
                <td colSpan={5} style={{ opacity: 0.65 }}>
                  No activity events recorded.
                </td>
              </tr>
            )}
            {filtered.map((ev, idx) => (
              <tr key={idx}>
                <td className="mono">{formatTimestamp(ev.timestamp_secs)}</td>
                <td><span className="pill muted">{ev.category}</span></td>
                <td>{ev.source}</td>
                <td className="log-event-msg">{ev.message}</td>
                <td><span className="pill cyan">{ev.status}</span></td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <div className="section-header" style={{ marginTop: 18 }}>
        <div>
          <h2 className="card-title-caps">Crash and Diagnostic Reports</h2>
          <p className="card-sub">
            Recent DisplayControl and WindowServer reports from macOS DiagnosticReports.
          </p>
        </div>
        <button className="btn btn-xs btn-hud" onClick={refreshDiagnostics}>
          Refresh Reports
        </button>
      </div>
      <div className="card table-card">
        {diagnostics.length === 0 ? (
          <div style={{ padding: 16, opacity: 0.65 }}>
            No recent DisplayControl or WindowServer crash reports found.
          </div>
        ) : (
          <table className="log-table">
            <thead>
              <tr>
                <th>Time</th>
                <th>Report</th>
                <th>Summary</th>
              </tr>
            </thead>
            <tbody>
              {diagnostics.map((item) => (
                <tr key={item.name}>
                  <td className="mono">{formatTimestamp(item.modified_secs)}</td>
                  <td className="mono">{item.name}</td>
                  <td>{item.summary}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}

function HotkeyField({
  title,
  description,
  value,
  onSave,
}: {
  title: string;
  description: string;
  value: string;
  onSave: (next: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    const next = draft.trim();
    if (next !== value) onSave(next);
  };
  return (
    <div className="inline-setting">
      <div>
        <span className="row-title">{title}</span>
        <span className="row-desc">{description}</span>
      </div>
      <input
        className="text-input"
        value={draft}
        placeholder="Option+P"
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") (e.target as HTMLInputElement).blur();
        }}
      />
    </div>
  );
}

export function SettingsView({
  settings,
  onUpdateSettings,
}: {
  settings: Settings;
  onUpdateSettings: (patch: Partial<Settings>) => void;
}) {
  return (
    <div className="settings-grid">
      <div className="card">
        <h3 className="card-title">Startup and Window Behavior</h3>
        <div className="control-stack">
          <label className="toggle-row">
            <div>
              <span className="row-title">Launch DisplayControl at Login</span>
              <span className="row-desc">Auto-start quietly when you log into macOS.</span>
            </div>
            <input
              type="checkbox"
              className="switch"
              checked={settings.launch_at_login}
              onChange={(e) => onUpdateSettings({ launch_at_login: e.target.checked })}
            />
          </label>
          <label className="toggle-row">
            <div>
              <span className="row-title">Close Window Hides to Menu Bar</span>
              <span className="row-desc">Keep the background fallback watcher alive.</span>
            </div>
            <input
              type="checkbox"
              className="switch"
              checked={settings.hide_to_tray_on_close}
              onChange={(e) => onUpdateSettings({ hide_to_tray_on_close: e.target.checked })}
            />
          </label>
          <label className="toggle-row">
            <div>
              <span className="row-title">Restore All Displays on Quit</span>
              <span className="row-desc">Re-enable built-in display before exiting.</span>
            </div>
            <input
              type="checkbox"
              className="switch"
              checked={settings.restore_on_quit}
              onChange={(e) => onUpdateSettings({ restore_on_quit: e.target.checked })}
            />
          </label>
        </div>
      </div>
      <div className="card">
        <h3 className="card-title">Global Shortcuts</h3>
        <div className="control-stack">
          <HotkeyField
            title="Cycle Profiles"
            description="Format: Option+P, Cmd+Option+P, Control+Shift+P. Leave blank to disable."
            value={settings.profile_hotkey}
            onSave={(profile_hotkey) => onUpdateSettings({ profile_hotkey })}
          />
          <HotkeyField
            title="Restore All Displays"
            description="Emergency global shortcut that re-enables every connected display."
            value={settings.restore_hotkey}
            onSave={(restore_hotkey) => onUpdateSettings({ restore_hotkey })}
          />
        </div>
      </div>
      <div className="card">
        <h3 className="card-title">
          Companion CLI (<span className="mono">displayctl</span>)
        </h3>
        <div className="cli-snippet mono">
          <div>$ displayctl list</div>
          <div>$ displayctl off builtin</div>
          <div>$ displayctl on all</div>
          <div>$ displayctl status</div>
        </div>
        <p className="cli-footer">DisplayControl v{APP_VERSION} · displayctl v{APP_VERSION}</p>
      </div>
    </div>
  );
}
