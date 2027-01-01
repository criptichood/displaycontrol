import { DisplayIcon } from "../components/Icons";
import { formatHotkey, formatMillions } from "../lib/format";
import type { ArrangeMode, DisplayInfo, DisplayTopology } from "../lib/types";

interface DisplaysViewProps {
  topology: DisplayTopology;
  arrangeMode: ArrangeMode;
  selectedId: number | null;
  pendingDisableId: number | null;
  confirmEnabled: boolean;
  profileHotkey: string;
  onArrangeMode: (mode: ArrangeMode) => void;
  onSelect: (cgId: number) => void;
  onToggle: (d: DisplayInfo, next: boolean, source?: string) => void;
  onSetPrimary: (d: DisplayInfo) => void;
  onTune: (cgId: number) => void;
  onRefresh: () => void;
}

export function DisplaysView({
  topology,
  arrangeMode,
  selectedId,
  pendingDisableId,
  confirmEnabled,
  profileHotkey,
  onArrangeMode,
  onSelect,
  onToggle,
  onSetPrimary,
  onTune,
  onRefresh,
}: DisplaysViewProps) {
  const activeDisplays = topology.displays.filter((d) => d.is_connected && d.is_active);
  const builtin = topology.displays.find((d) => d.is_builtin);
  const external = topology.displays.find((d) => !d.is_builtin && d.is_connected);
  const selected = topology.displays.find((d) => d.cg_id === selectedId) ?? topology.displays[0];

  return (
    <div className="displays-layout">
      <div className="displays-main">
        <div className="card canvas-card">
          <div className="card-header">
            <div>
              <h2 className="card-title-caps">Display Arrangement</h2>
              <p className="card-sub">
                Spatial coordinate layout from <span className="mono">CGDisplayBounds</span>.
              </p>
            </div>
            <div className="segmented">
              <button
                className={`seg-btn ${arrangeMode === "extend" ? "active" : ""}`}
                onClick={() => onArrangeMode("extend")}
              >
                EXTEND
              </button>
              <button
                className={`seg-btn ${arrangeMode === "mirror" ? "active" : ""}`}
                onClick={() => onArrangeMode("mirror")}
              >
                MIRROR
              </button>
            </div>
          </div>

          <div className="spatial-stage">
            <div className="spatial-grid" />
            <div className="spatial-scene">
              <svg viewBox="0 0 680 260" fill="none">
                <defs>
                  <linearGradient id="sBlue" x1="0" y1="0" x2="1" y2="1">
                    <stop offset="0%" stopColor="#3D7BFF" stopOpacity="0.42" />
                    <stop offset="100%" stopColor="#0B1633" stopOpacity="0.92" />
                  </linearGradient>
                  <linearGradient id="sCyan" x1="0" y1="0" x2="1" y2="1">
                    <stop offset="0%" stopColor="#00E676" stopOpacity="0.24" />
                    <stop offset="100%" stopColor="#0A142B" stopOpacity="0.92" />
                  </linearGradient>
                </defs>
                {builtin && (
                  <g
                    className={`iso-display ${builtin.is_active ? "" : "off"}`}
                    onClick={() => onSelect(builtin.cg_id)}
                  >
                    <polygon
                      points="100,82 268,52 268,170 100,202"
                      fill="url(#sBlue)"
                      stroke={selectedId === builtin.cg_id ? "#00F0FF" : "#5B8CFF"}
                      strokeWidth={selectedId === builtin.cg_id ? 2.4 : 1.6}
                    />
                    <polygon
                      points="100,202 268,170 332,200 162,238"
                      fill="rgba(61,123,255,0.16)"
                      stroke="rgba(130,190,255,0.45)"
                      strokeWidth="1.3"
                    />
                    <text x="184" y="126" textAnchor="middle" fill="#FFFFFF" fontSize="11.5" fontWeight="700">
                      BUILT-IN RETINA
                    </text>
                    <text x="184" y="143" textAnchor="middle" fill="#BBD6FF" fontSize="10" fontFamily="monospace">
                      {builtin.bounds.width}×{builtin.bounds.height}
                    </text>
                    <rect
                      x="150"
                      y="154"
                      width="66"
                      height="19"
                      rx="9"
                      fill={builtin.is_active ? (builtin.is_primary ? "#2563EB" : "#00B865") : "#FF5252"}
                    />
                    <text x="183" y="167" textAnchor="middle" fill="#FFFFFF" fontSize="9" fontWeight="700">
                      {!builtin.is_active ? "OFF" : builtin.is_primary ? "PRIMARY" : "ACTIVE"}
                    </text>
                  </g>
                )}
                {builtin && external && builtin.is_active && external.is_active && arrangeMode === "extend" && (
                  <path d="M 272 135 C 318 112, 342 152, 392 126" stroke="#00F0FF" strokeWidth="2.8" fill="none" strokeLinecap="round" />
                )}
                {external && (
                  <g
                    className={`iso-display ${external.is_active ? "" : "off"}`}
                    onClick={() => onSelect(external.cg_id)}
                  >
                    <polygon
                      points="386,50 584,84 584,198 386,164"
                      fill="url(#sCyan)"
                      stroke={selectedId === external.cg_id ? "#00F0FF" : "#00E676"}
                      strokeWidth={selectedId === external.cg_id ? 2.4 : 1.6}
                    />
                    <path d="M 478,180 478,214" stroke="rgba(130,220,255,0.55)" strokeWidth="5" strokeLinecap="round" />
                    <ellipse cx="478" cy="218" rx="36" ry="9" fill="rgba(0,196,255,0.18)" stroke="rgba(0,224,255,0.45)" strokeWidth="1.2" />
                    <text x="486" y="114" textAnchor="middle" fill="#FFFFFF" fontSize="12" fontWeight="700">
                      {external.name}
                    </text>
                    <text x="486" y="132" textAnchor="middle" fill="#B5F5FF" fontSize="10" fontFamily="monospace">
                      {external.bounds.width}×{external.bounds.height}
                    </text>
                    <rect
                      x="453"
                      y="143"
                      width="66"
                      height="19"
                      rx="9"
                      fill={external.is_active ? (external.is_primary ? "#2563EB" : "#00B865") : "#FF5252"}
                    />
                    <text x="486" y="156" textAnchor="middle" fill="#FFFFFF" fontSize="9" fontWeight="700">
                      {!external.is_active ? "OFF" : external.is_primary ? "PRIMARY" : "ACTIVE"}
                    </text>
                  </g>
                )}
              </svg>
            </div>
          </div>

          <div className="canvas-footer">
            <div className="legend-row">
              <span className="legend-item"><span className="swatch primary" />Primary</span>
              <span className="legend-item"><span className="swatch active" />Active</span>
              <span className="legend-item"><span className="swatch off" />OS-Disconnected</span>
            </div>
            <button className="btn btn-xs btn-hud" onClick={onRefresh}>
              Refresh &amp; Recalibrate
            </button>
          </div>
        </div>

        {builtin && !builtin.is_active && external?.is_active && (
          <div className="card" style={{ borderColor: "rgba(255,145,0,0.45)" }}>
            <p className="card-sub" style={{ margin: 0 }}>
              Built-in display is OFF. <strong>Automatic fallback is armed</strong>: if{" "}
              {external.name} disconnects, DisplayControl restores the built-in display immediately.
              On Intel Macs a hidden virtual display keeps WindowServer alive during the
              transition. If the screen stays dark after wake, press{" "}
              <kbd>{formatHotkey(profileHotkey)}</kbd> to cycle profiles and restore a display.
            </p>
          </div>
        )}

        <div className="section-header">
          <h2 className="card-title-caps">Connected Displays</h2>
        </div>
        <div className="display-cards-grid">
          {topology.displays.map((d) => {
            const locked = d.is_connected && d.is_active && activeDisplays.length <= 1;
            return (
              <div
                key={`${d.cg_id}-${d.persistent_uuid}`}
                className={`card display-card ${selectedId === d.cg_id ? (d.is_builtin ? "selected-blue" : "selected-green") : ""} ${!d.is_active || !d.is_connected ? "off" : ""}`}
                onClick={() => onSelect(d.cg_id)}
              >
                <div className="dc-top">
                  <div className="dc-title-wrap">
                    <div className={`dc-icon ${!d.is_builtin ? "green" : ""}`}>
                      <DisplayIcon isBuiltin={d.is_builtin} />
                    </div>
                    <div>
                      <div className="dc-name">
                        {d.name}{" "}
                        {!d.is_connected && <span className="pill muted">DISCONNECTED</span>}
                        {d.is_connected && d.is_primary && d.is_active && <span className="pill blue">PRIMARY</span>}
                        {locked && <span className="pill amber">LOCKED ON</span>}
                      </div>
                      <div className="dc-sub">
                        {d.is_connected ? `${d.connection} · CGID #${d.cg_id}` : "Unplugged · remembered"}
                      </div>
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    className={`switch ${!d.is_builtin ? "switch-green" : ""}`}
                    checked={d.is_connected && d.is_active && pendingDisableId !== d.cg_id}
                    disabled={!d.is_connected || locked}
                    title={!d.is_connected ? "Display is unplugged" : locked ? "Last active screen is locked ON (Never-Blind Guard)" : `Toggle ${d.name}`}
                    onClick={(e) => e.stopPropagation()}
                    onChange={(e) => onToggle(d, e.target.checked, "GUI")}
                  />
                </div>
                <div className="dc-specs">
                  <div><span className="spec-k">Native</span><span className="spec-v mono">{d.native_width}×{d.native_height}</span></div>
                  <div><span className="spec-k">Scaling</span><span className="spec-v mono">{d.hidpi ? "2×" : "1×"}</span></div>
                  <div><span className="spec-k">Refresh</span><span className="spec-v mono">{d.refresh_hz} Hz</span></div>
                </div>
                <div className="dc-actions">
                  <span className="dc-uuid mono">{d.persistent_uuid.slice(0, 20)}…</span>
                  <div style={{ display: "flex", gap: 6 }}>
                    {d.is_active && !d.is_primary && (
                      <button className="btn btn-xs btn-hud" onClick={(e) => { e.stopPropagation(); onSetPrimary(d); }}>
                        Set Primary
                      </button>
                    )}
                    <button className="btn btn-xs btn-hud" onClick={(e) => { e.stopPropagation(); onTune(d.cg_id); }}>
                      Tune Panel
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {selected && (
        <aside className="inspector card">
          <div className="insp-head">
            <h3 className="insp-title">{selected.name} // {selected.is_builtin ? "INTERNAL" : "EXTERNAL"}</h3>
            <div className={`insp-status ${selected.is_active ? "" : "off"}`}>
              [ {selected.is_active ? "ACTIVE · CONNECTED" : "OS-DISCONNECTED"} ]
            </div>
          </div>
          <div className="insp-hero">
            <div>
              <span className="insp-hero-label">Logical Size</span>
              <span className="insp-hero-size mono">{selected.bounds.width} × {selected.bounds.height}</span>
            </div>
            <span className="pill cyan">{selected.hidpi ? "HiDPI 2×" : "1×"}</span>
          </div>
          <div className="kv-list">
            <div className="kv-row"><span className="kv-k">Native Pixels</span><span className="kv-v mono">{selected.native_width} × {selected.native_height}</span></div>
            <div className="kv-row"><span className="kv-k">Pixel Load</span><span className="kv-v mono">{formatMillions(selected.native_width * selected.native_height)}</span></div>
            <div className="kv-row"><span className="kv-k">Refresh Rate</span><span className="kv-v mono">{selected.refresh_hz}.00 Hz</span></div>
            <div className="kv-row"><span className="kv-k">GPU Renderer</span><span className="kv-v mono">{topology.gpu_renderer}</span></div>
          </div>
          <div className="uuid-block mono">{selected.persistent_uuid}</div>
          <div className="alert-box">
            <span>
              {selected.is_active && activeDisplays.length <= 1
                ? "Last active screen locked ON by Never-Blind Guard. At least one display must stay active."
                : selected.is_builtin && selected.is_active && external?.is_active
                  ? "Turning the built-in display off arms automatic fallback: if the external display disconnects, the built-in is restored immediately. On Intel Macs a hidden virtual display stays alive so WindowServer never loses every screen."
                  : confirmEnabled
                    ? "Safe to disconnect: DisplayControl asks for confirmation before turning off a display and enforces the Never-Blind guard."
                    : "Safe to disconnect: DisplayControl enforces the Never-Blind guard and restores your built-in display on external unplug."}
            </span>
          </div>
          <div className="inspector-actions">
            <button
              className="btn btn-hud-danger"
              disabled={selected.is_active && activeDisplays.length <= 1}
              onClick={() => onToggle(selected, !selected.is_active, "Inspector")}
            >
              {selected.is_active ? "Disconnect Display (OS Level)" : "Turn Display Back ON"}
            </button>
            {selected.is_active && !selected.is_primary && (
              <button className="btn btn-cyber-blue" onClick={() => onSetPrimary(selected)}>
                Set as Primary Display
              </button>
            )}
            <button className="btn btn-hud" onClick={() => onTune(selected.cg_id)}>
              Open Resolution and Brightness
            </button>
          </div>
        </aside>
      )}
    </div>
  );
}
