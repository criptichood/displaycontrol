import type { ViewId } from "../lib/types";
import { APP_VERSION } from "../lib/version";
import { DisplayIcon } from "./Icons";

interface SidebarProps {
  view: ViewId;
  activeCount: number;
  eventCount: number;
  gpuRenderer: string;
  onSelectView: (v: ViewId) => void;
  onRestoreAll: () => void;
}

export function Sidebar({
  view,
  activeCount,
  eventCount,
  gpuRenderer,
  onSelectView,
  onRestoreAll,
}: SidebarProps) {
  return (
    <aside className="sidebar" aria-label="Primary navigation">
      <div className="brand">
        <div className="prism-logo" aria-hidden="true">
          <svg viewBox="0 0 64 64" fill="none">
            <defs>
              <linearGradient id="prismFillA" x1="10" y1="8" x2="54" y2="56" gradientUnits="userSpaceOnUse">
                <stop offset="0%" stopColor="#00F0FF" stopOpacity="0.45" />
                <stop offset="55%" stopColor="#3D7BFF" stopOpacity="0.32" />
                <stop offset="100%" stopColor="#7C4DFF" stopOpacity="0.48" />
              </linearGradient>
              <linearGradient id="prismStroke" x1="8" y1="12" x2="56" y2="52" gradientUnits="userSpaceOnUse">
                <stop offset="0%" stopColor="#7CF8FF" />
                <stop offset="50%" stopColor="#3D7BFF" />
                <stop offset="100%" stopColor="#B388FF" />
              </linearGradient>
            </defs>
            <polygon points="32,6 54,18 54,46 32,58 10,46 10,18" fill="url(#prismFillA)" stroke="url(#prismStroke)" strokeWidth="1.8" />
            <polyline points="10,18 32,30 54,18" stroke="#7CF8FF" strokeWidth="1.3" strokeOpacity="0.7" />
            <line x1="32" y1="30" x2="32" y2="58" stroke="#7CF8FF" strokeWidth="1.3" strokeOpacity="0.65" />
          </svg>
        </div>
        <div className="brand-name">DISPLAYCONTROL</div>
        <div className="brand-badge">v{APP_VERSION} · COREGRAPHICS</div>
      </div>

      <nav className="nav-list">
        <div className="nav-section-label">Workspace</div>
        <button className={`nav-item ${view === "displays" ? "active" : ""}`} onClick={() => onSelectView("displays")}>
          <DisplayIcon isBuiltin={true} />
          <span>Displays</span>
          <span className="nav-badge cyan">{activeCount}</span>
          <span className="nav-wave" aria-hidden="true" />
        </button>
        <button className={`nav-item ${view === "profiles" ? "active" : ""}`} onClick={() => onSelectView("profiles")}>
          <DisplayIcon isBuiltin={false} />
          <span>Profiles</span>
          <span className="nav-wave" aria-hidden="true" />
        </button>
        <button className={`nav-item ${view === "improve" ? "active" : ""}`} onClick={() => onSelectView("improve")}>
          <DisplayIcon isBuiltin={true} />
          <span>Res &amp; Brightness</span>
          <span className="nav-wave" aria-hidden="true" />
        </button>

        <div className="nav-section-label">Protection</div>
        <button className={`nav-item ${view === "safety" ? "active" : ""}`} onClick={() => onSelectView("safety")}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
            <path d="M12 22s8-4 8-10V5.2L12 2 4 5.2V12c0 6 8 10 8 10z" />
            <path d="m9 12 2 2 4-4" />
          </svg>
          <span>Safety Guard</span>
          <span className="nav-wave" aria-hidden="true" />
        </button>
        <button className={`nav-item ${view === "activity" ? "active" : ""}`} onClick={() => onSelectView("activity")}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
            <path d="M4 12h3.5l2.5-6 4 12 2.5-6H20" />
          </svg>
          <span>Activity Log</span>
          <span className="nav-badge amber">{eventCount}</span>
          <span className="nav-wave" aria-hidden="true" />
        </button>

        <div className="nav-section-label">System</div>
        <button className={`nav-item ${view === "settings" ? "active" : ""}`} onClick={() => onSelectView("settings")}>
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7">
            <circle cx="12" cy="12" r="3" />
            <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
          </svg>
          <span>Settings</span>
          <span className="nav-wave" aria-hidden="true" />
        </button>
      </nav>

      <div className="sidebar-footer">
        <div className="telemetry-card">
          <div className="tc-head">
            <div className="tc-meta">
              <span className="tc-machine">MacBookPro16,1</span>
              <span className="tc-gpu mono">{gpuRenderer}</span>
            </div>
          </div>
          <div className="micro-perf-row">
            <span className="mp-label">Micro Performance</span>
            <div className="mp-bars" aria-hidden="true">
              {[35, 55, 42, 74, 60, 88, 62, 50, 76, 44].map((h, i) => (
                <span key={i} style={{ height: `${h}%` }} />
              ))}
            </div>
          </div>
        </div>
        <button className="sidebar-restore-btn" onClick={onRestoreAll}>
          <span>Restore All</span>
          <kbd>⌘⌥⇧R</kbd>
        </button>
      </div>
    </aside>
  );
}
