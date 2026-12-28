import { useEffect, useMemo, useState } from "react";
import { Sidebar } from "./components/Sidebar";
import { TopBar } from "./components/TopBar";
import {
  applyProfile,
  getEvents,
  getProfiles,
  getSettings,
  getTopology,
  listenAutoRecovered,
  listenTopologyChanged,
  restoreAllDisplays,
  saveSettings,
  setDisplayEnabled,
  setPrimaryDisplay,
} from "./lib/api";
import type {
  ArrangeMode,
  DisplayInfo,
  DisplayProfile,
  DisplayTopology,
  EventEntry,
  Settings,
  ViewId,
} from "./lib/types";
import { DisplaysView } from "./views/DisplaysView";
import { ProfilesView } from "./views/ProfilesView";
import { ResBrightnessView } from "./views/ResBrightnessView";
import { ActivityView, SafetyView, SettingsView } from "./views/SecondaryViews";

export default function App() {
  const [view, setView] = useState<ViewId>("displays");
  const [topology, setTopology] = useState<DisplayTopology>({
    displays: [],
    arrange_mode: "extend",
    gpu_renderer: "CoreGraphics WindowServer",
  });
  const [arrangeMode, setArrangeMode] = useState<ArrangeMode>("extend");
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [improveId, setImproveId] = useState<number | null>(null);
  const [trayOpen, setTrayOpen] = useState(false);
  const [profiles, setProfiles] = useState<DisplayProfile[]>([]);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [events, setEvents] = useState<EventEntry[]>([]);
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const [pendingRevert, setPendingRevert] = useState<{ cgId: number; name: string; remaining: number } | null>(null);

  function showToast(msg: string) {
    setToastMsg(msg);
    window.setTimeout(() => setToastMsg((cur) => (cur === msg ? null : cur)), 2800);
  }

  async function refreshAll() {
    try {
      const [topo, profs, sets, evs] = await Promise.all([
        getTopology(),
        getProfiles(),
        getSettings(),
        getEvents(),
      ]);
      setTopology(topo);
      setProfiles(profs);
      setSettings(sets);
      setEvents(evs.slice().reverse());
      if (selectedId === null && topo.displays.length > 0) {
        const ext = topo.displays.find((d) => !d.is_builtin);
        setSelectedId((ext ?? topo.displays[0]).cg_id);
      }
      if (improveId === null && topo.displays.length > 0) {
        const builtin = topo.displays.find((d) => d.is_builtin);
        setImproveId((builtin ?? topo.displays[0]).cg_id);
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  useEffect(() => {
    void refreshAll();
    let unTopo: (() => void) | undefined;
    let unRec: (() => void) | undefined;
    void listenTopologyChanged((topo) => {
      setTopology(topo);
      void getEvents().then((evs) => setEvents(evs.slice().reverse()));
    }).then((fn) => (unTopo = fn));
    void listenAutoRecovered((note) => showToast(note)).then((fn) => (unRec = fn));
    return () => {
      unTopo?.();
      unRec?.();
    };
  }, []);

  useEffect(() => {
    if (!pendingRevert) return;
    const id = window.setInterval(() => {
      setPendingRevert((cur) => {
        if (!cur) return null;
        if (cur.remaining <= 1) {
          void setDisplayEnabled(cur.cgId, true, "Auto-Revert").then(setTopology).catch(() => {});
          showToast(`Auto-reverted ${cur.name} back ON.`);
          return null;
        }
        return { ...cur, remaining: cur.remaining - 1 };
      });
    }, 1000);
    return () => window.clearInterval(id);
  }, [pendingRevert?.cgId]);

  const activeDisplays = useMemo(
    () => topology.displays.filter((d) => d.is_connected && d.is_active),
    [topology.displays],
  );
  const totalPixels = useMemo(
    () => activeDisplays.reduce((sum, d) => sum + d.native_width * d.native_height, 0),
    [activeDisplays],
  );

  async function handleToggle(disp: DisplayInfo, nextEnabled: boolean, source = "GUI") {
    try {
      const updated = await setDisplayEnabled(disp.cg_id, nextEnabled, source);
      setTopology(updated);
      setEvents((await getEvents()).slice().reverse());
      if (!nextEnabled && settings?.confirm_enabled) {
        setPendingRevert({ cgId: disp.cg_id, name: disp.name, remaining: settings.confirm_seconds });
      } else {
        showToast(`${disp.name} turned ${nextEnabled ? "ON" : "OFF"}.`);
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleSetPrimary(disp: DisplayInfo) {
    try {
      setTopology(await setPrimaryDisplay(disp.cg_id));
      showToast(`${disp.name} is now Primary.`);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleApplyProfile(profileId: string, name: string) {
    try {
      setTopology(await applyProfile(profileId));
      setEvents((await getEvents()).slice().reverse());
      showToast(`Applied profile: ${name}`);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleRestoreAll(source = "Top Bar") {
    try {
      setPendingRevert(null);
      setTopology(await restoreAllDisplays(source));
      setEvents((await getEvents()).slice().reverse());
      showToast("All connected displays restored.");
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleUpdateSettings(patch: Partial<Settings>) {
    if (!settings) return;
    const next = { ...settings, ...patch };
    setSettings(next);
    try {
      setSettings(await saveSettings(next));
      showToast("Preferences saved.");
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <div className="desktop-backdrop">
      <div className="ambient-glow glow-cyan" aria-hidden="true" />
      <div className="ambient-glow glow-indigo" aria-hidden="true" />

      <div className="app-shell">
        <Sidebar
          view={view}
          activeCount={activeDisplays.length}
          eventCount={events.length}
          gpuRenderer={topology.gpu_renderer}
          onSelectView={setView}
          onRestoreAll={() => void handleRestoreAll("Sidebar")}
        />
        <div className="main-column">
          <TopBar
            view={view}
            activeCount={activeDisplays.length}
            totalPixels={totalPixels}
            onToggleTray={() => setTrayOpen((o) => !o)}
            onRestoreAll={() => void handleRestoreAll("Top Bar")}
          />
          <main className="content-area">
            {view === "displays" && (
              <DisplaysView
                topology={topology}
                arrangeMode={arrangeMode}
                selectedId={selectedId}
                confirmSeconds={settings?.confirm_seconds ?? 15}
                onArrangeMode={setArrangeMode}
                onSelect={setSelectedId}
                onToggle={(d, next, src) => void handleToggle(d, next, src)}
                onSetPrimary={(d) => void handleSetPrimary(d)}
                onTune={(id) => { setImproveId(id); setView("improve"); }}
                onRefresh={() => void refreshAll()}
              />
            )}
            {view === "profiles" && (
              <ProfilesView
                profiles={profiles}
                settings={settings}
                onApplyProfile={(id, name) => void handleApplyProfile(id, name)}
                onUpdateSettings={(p) => void handleUpdateSettings(p)}
              />
            )}
            {view === "improve" && (
              <ResBrightnessView
                topology={topology}
                targetId={improveId}
                onSelectTarget={setImproveId}
              />
            )}
            {view === "safety" && settings && (
              <SafetyView settings={settings} onUpdateSettings={(p) => void handleUpdateSettings(p)} />
            )}
            {view === "activity" && <ActivityView events={events} />}
            {view === "settings" && settings && (
              <SettingsView settings={settings} onUpdateSettings={(p) => void handleUpdateSettings(p)} />
            )}
          </main>
        </div>

        {trayOpen && (
          <div className="tray-popover">
            <div className="tray-header"><span>TRAY CONTROL</span><span className="mono">⌘⌥⇧R</span></div>
            <div className="tray-list">
              {topology.displays.map((d) => (
                <button
                  key={d.cg_id}
                  className="tray-item"
                  disabled={d.is_active && activeDisplays.length <= 1}
                  onClick={() => void handleToggle(d, !d.is_active, "Tray")}
                >
                  <span>{d.is_active ? "✓" : "○"} {d.name}</span>
                </button>
              ))}
            </div>
            <div className="tray-divider" />
            <button className="tray-action danger" onClick={() => { setTrayOpen(false); void handleRestoreAll("Tray"); }}>
              Restore All Displays
            </button>
          </div>
        )}
      </div>

      {pendingRevert && (
        <div className="modal-backdrop">
          <div className="modal-card">
            <h2 className="modal-title">Keep {pendingRevert.name} Off?</h2>
            <p className="modal-desc">
              Auto-reverting in <strong className="mono">{pendingRevert.remaining}s</strong> unless you confirm.
            </p>
            <div className="modal-actions">
              <button
                className="btn btn-hud"
                onClick={() => {
                  const d = topology.displays.find((x) => x.cg_id === pendingRevert.cgId);
                  setPendingRevert(null);
                  if (d) void handleToggle(d, true, "Revert");
                }}
              >
                Revert Now
              </button>
              <button className="btn btn-cyber-primary" onClick={() => setPendingRevert(null)}>
                Keep Off
              </button>
            </div>
          </div>
        </div>
      )}

      {toastMsg && (
        <div className="toast-container">
          <div className="toast">{toastMsg}</div>
        </div>
      )}
    </div>
  );
}
