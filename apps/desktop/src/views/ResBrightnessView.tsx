import { useEffect, useRef, useState } from "react";
import { DisplayIcon } from "../components/Icons";
import { computeGammaPath, computeMonitorFilter } from "../lib/format";
import type { DisplayInfo, DisplayTopology } from "../lib/types";

interface ResBrightnessViewProps {
  topology: DisplayTopology;
  targetId: number | null;
  onSelectTarget: (cgId: number) => void;
  onSetBrightness: (cgId: number, brightness: number) => void;
  onSetTone: (cgId: number, warmthK: number, contrast: number) => void;
}

export function ResBrightnessView({
  topology,
  targetId,
  onSelectTarget,
  onSetBrightness,
  onSetTone,
}: ResBrightnessViewProps) {
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const [brightness, setBrightness] = useState(82);
  const [warmthK, setWarmthK] = useState(6500);
  const [contrast, setContrast] = useState(100);
  const dropdownRef = useRef<HTMLDivElement>(null);
  const brightnessTimer = useRef<number | null>(null);
  const toneTimer = useRef<number | null>(null);

  const target: DisplayInfo | undefined =
    topology.displays.find((d) => d.cg_id === targetId) ?? topology.displays[0];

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

  useEffect(() => {
    if (brightnessTimer.current !== null) {
      window.clearTimeout(brightnessTimer.current);
      brightnessTimer.current = null;
    }
    if (toneTimer.current !== null) {
      window.clearTimeout(toneTimer.current);
      toneTimer.current = null;
    }
    if (!target) return;
    setBrightness(target.brightness);
    setWarmthK(target.warmth_k);
    setContrast(target.contrast);
    // Sync local controls only when the selected display changes so pending
    // drag values are never overwritten by an earlier debounced backend reply.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target?.cg_id]);

  useEffect(
    () => () => {
      if (brightnessTimer.current !== null) window.clearTimeout(brightnessTimer.current);
      if (toneTimer.current !== null) window.clearTimeout(toneTimer.current);
    },
    [],
  );

  if (!target) return null;

  const active = target.is_active;
  const brightnessSupported = target.brightness_supported;
  const brightnessDisabled = !active || !brightnessSupported;
  const toneDisabled = !active;

  const scheduleBrightness = (value: number) => {
    if (brightnessDisabled) return;
    if (brightnessTimer.current !== null) window.clearTimeout(brightnessTimer.current);
    const cgId = target.cg_id;
    brightnessTimer.current = window.setTimeout(() => {
      brightnessTimer.current = null;
      onSetBrightness(cgId, value);
    }, 120);
  };

  const scheduleTone = (nextWarmth: number, nextContrast: number) => {
    if (toneDisabled) return;
    if (toneTimer.current !== null) window.clearTimeout(toneTimer.current);
    const cgId = target.cg_id;
    toneTimer.current = window.setTimeout(() => {
      toneTimer.current = null;
      onSetTone(cgId, nextWarmth, nextContrast);
    }, 120);
  };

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
              <span className="pill cyan">{target.is_primary ? "Primary" : active ? "Active" : "OFF"}</span>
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
                {!active
                  ? "Display is off. Turn it on to adjust brightness and tone."
                  : brightnessSupported
                    ? "Real display brightness plus software warmth and contrast; tone resets on quit."
                    : "This display has no software brightness control — use its physical buttons. Software warmth and contrast still apply and reset on quit."}
              </p>
            </div>
            <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
              {!brightnessSupported && <span className="pill muted">Brightness unsupported</span>}
              <span className="pill cyan">{target.hidpi ? "HiDPI 2×" : "1×"}</span>
            </div>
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
              {brightnessSupported ? `${brightness}%` : "brightness n/a"} · {warmthK}K · {(contrast / 100).toFixed(2)}×
            </div>
          </div>
          <div className="slider-group">
            <div className="slider-row">
              <div className="slider-label-row">
                <span>Brightness</span>
                <span
                  className={`mono ${brightnessDisabled ? "" : "cyan-text"}`}
                  style={brightnessDisabled ? { opacity: 0.55 } : undefined}
                >
                  {brightnessSupported ? `${brightness}%` : "Not supported"}
                </span>
              </div>
              <input
                type="range"
                className="range-cyan"
                min={10}
                max={100}
                value={brightness}
                disabled={brightnessDisabled}
                title={
                  !active
                    ? "Display is off"
                    : !brightnessSupported
                      ? "This display does not support software brightness control"
                      : "Display brightness"
                }
                onChange={(e) => {
                  const value = Number(e.target.value);
                  setBrightness(value);
                  scheduleBrightness(value);
                }}
              />
            </div>
            <div className="slider-row">
              <div className="slider-label-row">
                <span>Warmth (Gamma Shift)</span>
                <span
                  className="mono amber-text"
                  style={toneDisabled ? { opacity: 0.55 } : undefined}
                >
                  {warmthK} K
                </span>
              </div>
              <input
                type="range"
                className="range-amber"
                min={3800}
                max={6500}
                step={100}
                value={warmthK}
                disabled={toneDisabled}
                title={toneDisabled ? "Turn the display on to adjust tone" : "Software gamma warmth"}
                onChange={(e) => {
                  const value = Number(e.target.value);
                  setWarmthK(value);
                  scheduleTone(value, contrast);
                }}
              />
            </div>
            <div className="slider-row">
              <div className="slider-label-row">
                <span>Contrast</span>
                <span
                  className="mono violet-text"
                  style={toneDisabled ? { opacity: 0.55 } : undefined}
                >
                  {contrast}%
                </span>
              </div>
              <input
                type="range"
                className="range-violet"
                min={80}
                max={130}
                value={contrast}
                disabled={toneDisabled}
                title={toneDisabled ? "Turn the display on to adjust contrast" : "Software gamma contrast"}
                onChange={(e) => {
                  const value = Number(e.target.value);
                  setContrast(value);
                  scheduleTone(warmthK, value);
                }}
              />
            </div>
          </div>
          <div style={{ marginTop: 12 }}>
            <button
              className="btn btn-xs btn-hud"
              disabled={!active}
              onClick={() => {
                if (brightnessTimer.current !== null) {
                  window.clearTimeout(brightnessTimer.current);
                  brightnessTimer.current = null;
                }
                if (toneTimer.current !== null) {
                  window.clearTimeout(toneTimer.current);
                  toneTimer.current = null;
                }
                setBrightness(82);
                setWarmthK(6500);
                setContrast(100);
                if (brightnessSupported) onSetBrightness(target.cg_id, 82);
                if (!toneDisabled) onSetTone(target.cg_id, 6500, 100);
              }}
            >
              Reset Brightness and Tone
            </button>
          </div>
        </div>
      </div>
    </>
  );
}
