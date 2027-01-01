import { useEffect, useMemo, useState } from "react";
import { Sidebar } from "./components/Sidebar";
import { TopBar } from "./components/TopBar";
import {
  applyProfile,
  clearEvents,
  cycleProfile,
  getActiveProfileId,
  getEvents,
  getProfiles,
  getSettings,
  getTopology,
  listenAutoRecovered,
  listenHotkeyResult,
  listenTopologyChanged,
  restoreAllDisplays,
  saveSettings,
  setDisplayBrightness,
  setDisplayEnabled,
  setDisplayTone,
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
  const [activeProfileId, setActiveProfileId] = useState<string | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [events, setEvents] = useState<EventEntry[]>([]);
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const [pendingDisable, setPendingDisable] = useState<{ display: DisplayInfo; source: string } | null>(null);

  function showToast(msg: string) {
    setToastMsg(msg);
    window.setTimeout(() => setToastMsg((cur) => (cur === msg ? null : cur)), 2800);
  }

  async function refreshAll() {
    try {
      const [topo, profs, sets, evs, activeProfile] = await Promise.all([
        getTopology(),
        getProfiles(),
        getSettings(),
        getEvents(),
        getActiveProfileId(),
      ]);
      setTopology(topo);
      setProfiles(profs);
      setSettings(sets);
      setEvents(evs.slice().reverse());
      setActiveProfileId(activeProfile);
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
    let unHotkey: (() => void) | undefined;
    void listenTopologyChanged((topo) => {
      setTopology(topo);
      void getEvents().then((evs) => setEvents(evs.slice().reverse()));
      void getActiveProfileId().then(setActiveProfileId).catch(() => {});
    }).then((fn) => (unTopo = fn));
    void listenAutoRecovered((note) => showToast(note)).then((fn) => (unRec = fn));
    void listenHotkeyResult((note) => showToast(note)).then((fn) => (unHotkey = fn));
    return () => {
      unTopo?.();
      unRec?.();
      unHotkey?.();
    };
  }, []);

  useEffect(() => {
    if (!pendingDisable) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setPendingDisable(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pendingDisable]);

  const activeDisplays = useMemo(
    () => topology.displays.filter((d) => d.is_connected && d.is_active),
    [topology.displays],
  );
  const totalPixels = useMemo(
    () => activeDisplays.reduce((sum, d) => sum + d.native_width * d.native_height, 0),
    [activeDisplays],
  );

  async function executeToggle(disp: DisplayInfo, nextEnabled: boolean, source = "GUI") {
    // Optimistically reflect the toggle immediately so the UI responds without a spinner lag.
    setTopology((cur) => ({
      ...cur,
      displays: cur.displays.map((d) =>
        d.cg_id === disp.cg_id ? { ...d, is_active: nextEnabled } : d,
      ),
    }));
    try {
      const updated = await setDisplayEnabled(disp.cg_id, nextEnabled, source);
      setTopology(updated);
      setEvents((await getEvents()).slice().reverse());
      showToast(`${disp.name} turned ${nextEnabled ? "ON" : "OFF"}.`);
    } catch (err) {
      void getTopology().then(setTopology).catch(() => {});
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  function handleToggle(disp: DisplayInfo, nextEnabled: boolean, source = "GUI") {
    if (!nextEnabled && settings?.confirm_enabled) {
      setPendingDisable({ display: disp, source });
      return;
    }
    void executeToggle(disp, nextEnabled, source);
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
      setActiveProfileId(profileId);
      setEvents((await getEvents()).slice().reverse());
      showToast(`Applied profile: ${name}`);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleCycleProfile() {
    try {
      const topo = await cycleProfile();
      setTopology(topo);
      setEvents((await getEvents()).slice().reverse());
      void getActiveProfileId().then(setActiveProfileId).catch(() => {});
      showToast("Switched to the next profile.");
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleSetBrightness(cgId: number, brightness: number) {
    try {
      setTopology(await setDisplayBrightness(cgId, brightness));
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleSetTone(cgId: number, warmthK: number, contrast: number) {
    try {
      setTopology(await setDisplayTone(cgId, warmthK, contrast));
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleClearEvents() {
    try {
      await clearEvents();
      setEvents([]);
      showToast("Activity log cleared.");
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleRestoreAll(source = "Top Bar") {
    try {
      setPendingDisable(null);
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
                pendingDisableId={pendingDisable?.display.cg_id ?? null}
                confirmEnabled={settings?.confirm_enabled ?? true}
                profileHotkey={settings?.profile_hotkey ?? "Option+P"}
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
                activeProfileId={activeProfileId}
                onApplyProfile={(id, name) => void handleApplyProfile(id, name)}
                onCycleProfile={() => void handleCycleProfile()}
                onUpdateSettings={(p) => void handleUpdateSettings(p)}
              />
            )}
            {view === "improve" && (
              <ResBrightnessView
                topology={topology}
                targetId={improveId}
                onSelectTarget={setImproveId}
                onSetBrightness={(cgId, brightness) => void handleSetBrightness(cgId, brightness)}
                onSetTone={(cgId, warmthK, contrast) =>
                  void handleSetTone(cgId, warmthK, contrast)
                }
              />
            )}
            {view === "safety" && settings && (
              <SafetyView settings={settings} onUpdateSettings={(p) => void handleUpdateSettings(p)} />
            )}
            {view === "activity" && (
              <ActivityView events={events} onClearEvents={() => void handleClearEvents()} />
            )}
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

      {pendingDisable && (
        <div className="modal-backdrop" onClick={() => setPendingDisable(null)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <h2 className="modal-title">Turn Off {pendingDisable.display.name}?</h2>
            <p className="modal-desc">
              {pendingDisable.display.is_builtin
                ? "Your external display stays on. Automatic fallback is armed: if the external display disconnects, DisplayControl restores the built-in immediately. On Intel Macs a hidden virtual display keeps WindowServer alive during the transition."
                : "Your other active display stays on. DisplayControl automatically restores your built-in screen if your external display is unplugged."}
            </p>
            <div className="modal-actions">
              <button className="btn btn-hud" onClick={() => setPendingDisable(null)}>
                Cancel
              </button>
              <button
                className="btn btn-hud-danger"
                onClick={() => {
                  const { display, source } = pendingDisable;
                  setPendingDisable(null);
                  void executeToggle(display, false, source);
                }}
              >
                Turn Off Display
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
