import { useEffect, useRef, useState } from "react";
import { DisplayIcon } from "../components/Icons";
import { computeGammaPath, computeMonitorFilter } from "../lib/format";
import type { DisplayInfo, DisplayTopology } from "../lib/types";

interface ResBrightnessViewProps {
  topology: DisplayTopology;
  targetId: number | null;
  onSelectTarget: (cgId: number) => void;
}

export function ResBrightnessView({
  topology,
  targetId,
  onSelectTarget,
}: ResBrightnessViewProps) {
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const [brightness, setBrightness] = useState(82);
  const [warmthK, setWarmthK] = useState(6500);
  const [contrast, setContrast] = useState(100);
  const dropdownRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onDocClick = (e: MouseEvent) => {
      if (dropdownRef.current && !dropdownRef.current.contains(e.target as Node)) {
        setDropdownOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setDropdownOpen(false);
    };
    document.addEventListener("click", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("click", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, []);

  const target: DisplayInfo | undefined =
    topology.displays.find((d) => d.cg_id === targetId) ?? topology.displays[0];
  if (!target) return null;

  const modes =
    target.modes.length > 0
      ? target.modes
      : [
          {
            logical_width: target.bounds.width,
            logical_height: target.bounds.height,
            pixel_width: target.native_width,
            pixel_height: target.native_height,
            refresh_hz: target.refresh_hz,
            hidpi: target.hidpi,
          },
        ];

  return (
    <>
      <div className="improve-picker-bar">
        <div className="custom-select" ref={dropdownRef}>
          <button
            type="button"
            className="custom-select-trigger"
            aria-expanded={dropdownOpen}
            onClick={() => setDropdownOpen((o) => !o)}
          >
            <span className="cs-trigger-main">
              <span className="cs-icon">
                <DisplayIcon isBuiltin={target.is_builtin} />
              </span>
              <span className="cs-text">
                <span className="cs-name">{target.name}</span>
                <span className="cs-meta mono">
                  {target.bounds.width}×{target.bounds.height} · {target.hidpi ? "2×" : "1×"} ·{" "}
                  {target.refresh_hz} Hz
                </span>
              </span>
            </span>
            <span className="cs-right">
              <span className="pill cyan">{target.is_primary ? "Primary" : "Active"}</span>
            </span>
          </button>
          {dropdownOpen && (
            <div className="custom-select-menu">
              {topology.displays.map((item) => (
                <button
                  key={item.cg_id}
                  className={`cs-option ${item.cg_id === target.cg_id ? "selected" : ""}`}
                  onClick={() => {
                    onSelectTarget(item.cg_id);
                    setDropdownOpen(false);
                  }}
                >
                  <span className="cs-trigger-main">
                    <span className="cs-icon">
                      <DisplayIcon isBuiltin={item.is_builtin} />
                    </span>
                    <span className="cs-text">
                      <span className="cs-name">{item.name}</span>
                      <span className="cs-meta mono">
                        {item.connection} · {item.native_width}×{item.native_height}
                      </span>
                    </span>
                  </span>
                  <span className="pill muted">
                    {item.is_primary ? "Primary" : item.is_active ? "ON" : "OFF"}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      </div>

      <div className="improve-grid">
        <div className="card">
          <div className="card-header">
            <div>
              <h3 className="card-title">Resolution and Scaling</h3>
              <p className="card-sub">
                {target.name} · {target.connection}
              </p>
            </div>
            <span className="pill cyan">{target.hidpi ? "HiDPI 2×" : "1×"}</span>
          </div>
          <div className="mode-list">
            {modes.map((m) => (
              <div key={`${m.logical_width}x${m.logical_height}`} className="mode-option active">
                <span>
                  <strong>
                    {m.logical_width} × {m.logical_height}
                  </strong>{" "}
                  <span className="mono" style={{ color: "var(--text-secondary)", fontSize: 11.5 }}>
                    ({m.pixel_width}×{m.pixel_height})
                  </span>
                </span>
                <span className="pill cyan">{m.hidpi ? "HiDPI 2×" : "1×"}</span>
              </div>
            ))}
          </div>
        </div>

        <div className="card">
          <div className="card-header">
            <div>
              <h3 className="card-title">Brightness and Tone</h3>
              <p className="card-sub">
                Software warmth and contrast reset on quit or <kbd>⌘⌥⇧R</kbd>.
              </p>
            </div>
            <button
              className="btn btn-xs btn-hud"
              onClick={() => {
                setBrightness(82);
                setWarmthK(6500);
                setContrast(100);
              }}
            >
              Reset
            </button>
          </div>
          <div className="tone-preview">
            <div className="tone-grid" />
            <svg
              className="tone-monitor-svg"
              style={{ filter: computeMonitorFilter(brightness, warmthK, contrast) }}
              viewBox="0 0 380 148"
              fill="none"
            >
              <rect x="74" y="10" width="232" height="106" rx="10" fill="rgba(10,28,58,0.92)" stroke="#00F0FF" strokeWidth="2" />
              <rect x="92" y="26" width="106" height="74" rx="5" fill="rgba(0,180,255,0.06)" stroke="rgba(120,190,255,0.2)" />
              <path d={computeGammaPath(contrast)} stroke="#00F0FF" strokeWidth="2.4" strokeLinecap="round" />
              <line x1="210" y1="36" x2="286" y2="36" stroke="rgba(255,255,255,0.18)" strokeWidth="3" strokeLinecap="round" />
              <circle cx={210 + ((brightness - 10) / 90) * 76} cy="36" r="4" fill="#00F0FF" />
              <line x1="210" y1="49" x2="286" y2="49" stroke="rgba(255,255,255,0.18)" strokeWidth="3" strokeLinecap="round" />
              <circle cx={210 + ((warmthK - 3800) / 2700) * 76} cy="49" r="4" fill="#FF9100" />
              <line x1="210" y1="62" x2="286" y2="62" stroke="rgba(255,255,255,0.18)" strokeWidth="3" strokeLinecap="round" />
              <circle cx={210 + ((contrast - 80) / 50) * 76} cy="62" r="4" fill="#7C7BFF" />
            </svg>
            <div className="tone-preview-meta mono">
              {brightness}% · {warmthK}K · {(contrast / 100).toFixed(2)}×
            </div>
          </div>
          <div className="slider-group">
            <div className="slider-row">
              <div className="slider-label-row">
                <span>Brightness</span>
                <span className="mono cyan-text">{brightness}%</span>
              </div>
              <input type="range" className="range-cyan" min={10} max={100} value={brightness} onChange={(e) => setBrightness(Number(e.target.value))} />
            </div>
            <div className="slider-row">
              <div className="slider-label-row">
                <span>Warmth (Gamma Shift)</span>
                <span className="mono amber-text">{warmthK} K</span>
              </div>
              <input type="range" className="range-amber" min={3800} max={6500} step={100} value={warmthK} onChange={(e) => setWarmthK(Number(e.target.value))} />
            </div>
            <div className="slider-row">
              <div className="slider-label-row">
                <span>Contrast</span>
                <span className="mono violet-text">{contrast}%</span>
              </div>
              <input type="range" className="range-violet" min={80} max={130} value={contrast} onChange={(e) => setContrast(Number(e.target.value))} />
            </div>
          </div>
        </div>
      </div>
    </>
  );
}
