import { useMemo, useState } from "react";
import { formatTimestamp } from "../lib/format";
import type { EventEntry, Settings } from "../lib/types";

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
            <span className="status-dot neutral" />
            <div>
              <span className="row-title">Emergency Restore Shortcut</span>
              <span className="row-desc">Global hotkey re-enables all online displays.</span>
            </div>
            <kbd>⌘⌥⇧R</kbd>
          </div>
        </div>
      </div>
      <div className="card">
        <h3 className="card-title">Recovery Controls</h3>
        <div className="control-stack">
          <label className="toggle-row">
            <div>
              <span className="row-title">Auto-Revert Confirmation Dialog</span>
              <span className="row-desc">Ask for confirmation after turning a display off.</span>
            </div>
            <input
              type="checkbox"
              className="switch switch-green"
              checked={settings.confirm_enabled}
              onChange={(e) => onUpdateSettings({ confirm_enabled: e.target.checked })}
            />
          </label>
          <div className="slider-row">
            <div className="slider-label-row">
              <span>Confirmation Countdown</span>
              <span className="mono cyan-text">{settings.confirm_seconds} s</span>
            </div>
            <input
              type="range"
              min={5}
              max={30}
              step={5}
              value={settings.confirm_seconds}
              onChange={(e) => onUpdateSettings({ confirm_seconds: Number(e.target.value) })}
            />
          </div>
        </div>
      </div>
    </div>
  );
}

export function ActivityView({ events }: { events: EventEntry[] }) {
  const [filter, setFilter] = useState("all");
  const [search, setSearch] = useState("");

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
        <input
          type="search"
          className="search-input"
          placeholder="Filter events…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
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
    </>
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
              <span className="row-desc">Start quietly in the macOS Menu Bar.</span>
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
        <h3 className="card-title">
          Companion CLI (<span className="mono">displayctl</span>)
        </h3>
        <div className="cli-snippet mono">
          <div>$ displayctl list</div>
          <div>$ displayctl off builtin</div>
          <div>$ displayctl on all</div>
          <div>$ displayctl status</div>
        </div>
      </div>
    </div>
  );
}
