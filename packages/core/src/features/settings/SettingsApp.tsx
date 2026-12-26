import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { getVersion } from "@tauri-apps/api/app";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { BellRing, Info, Minus, SlidersHorizontal, Volume2, X } from "lucide-react";

import { loadConfig, onConfigUpdated, resetConfig, writeConfig } from "@/lib/config";
import { inTauri } from "@/lib/env";
import type { TremConfig } from "@/lib/types";
import { versionLabel } from "@/lib/version";

import { AboutPage } from "./AboutPage";
import { AlertsPage } from "./AlertsPage";
import { GeneralPage } from "./GeneralPage";
import type { Settings } from "./settings";
import { SoundPage } from "./SoundPage";
import { useStationTree } from "./stations";

/**
 * The settings window: the frame around four pages, each only what is used
 * (GeneralPage, AlertsPage, SoundPage, AboutPage).
 *
 * Every change is saved at once (config.rs broadcasts it to the main window).
 * The page also follows changes made elsewhere — the main window moves the
 * station when its list changes — so it never writes back an old copy.
 *
 * The web has no second window: the same page opens over the map
 * (`SettingsModal`), without what only the desktop does — bringing a window
 * forward, the picture-in-picture window, starting with the system, updating itself.
 */
const TABS = [
  { id: "general", label: "一般", icon: SlidersHorizontal },
  { id: "alerts", label: "警報", icon: BellRing },
  { id: "sound", label: "音效", icon: Volume2 },
  { id: "about", label: "關於", icon: Info },
] as const;
type Tab = (typeof TABS)[number];
const TAB_KEY = "setting-tab";

/** The page open last time. */
function savedTab(): Tab {
  const saved = localStorage.getItem(TAB_KEY);
  return TABS.find((t) => t.id === saved) ?? TABS[0];
}

export function SettingsApp({ onClose }: { onClose?: () => void }) {
  const [tab, setTab] = useState(savedTab);
  const [config, setConfig] = useState<TremConfig | null>(null);
  // Asked for as the window opens, so 關於 has it from its first frame.
  const [version, setVersion] = useState("");
  const [status, setStatus] = useState("");
  // Here rather than in AboutPage: any press on a tab, the open one included, takes the question back.
  const [confirmReset, setConfirmReset] = useState(false);
  const stations = useStationTree(config ? String(config["realtime-station-id"]) : "");

  useEffect(() => {
    void loadConfig(true).then(setConfig);
    const unlisten = onConfigUpdated(setConfig);
    if (inTauri) {
      void getVersion()
        .then((v) => setVersion(versionLabel(v)))
        .catch(() => {});
    }
    return () => void unlisten.then((un) => un());
  }, []);

  // A message fades after a few seconds.
  useEffect(() => {
    if (!status) return;
    const timer = setTimeout(() => setStatus(""), 3500);
    return () => clearTimeout(timer);
  }, [status]);

  if (!config) {
    return <div className="settings-loading">載入中…</div>;
  }

  const save = (next: TremConfig) => {
    setConfig(next);
    void writeConfig(next).catch((error) => setStatus(`儲存失敗：${String(error)}`));
  };
  const settings: Settings = {
    config,
    save,
    box: (key) => ({
      checked: !!config["check-box"][key],
      onChange: (on) => save({ ...config, "check-box": { ...config["check-box"], [key]: on } }),
    }),
    say: setStatus,
  };

  const selectTab = (next: Tab) => {
    setTab(next);
    setConfirmReset(false);
    localStorage.setItem(TAB_KEY, next.id);
  };

  const reset = async () => {
    setConfirmReset(false);
    setConfig(await resetConfig());
    setStatus("已還原預設設定");
  };

  return (
    <div className={onClose ? "settings-shell is-embedded" : "settings-shell"}>
      <aside className="settings-sidebar" data-tauri-drag-region>
        <div className="settings-brand" data-tauri-drag-region>
          TREM Lite
        </div>
        <nav>
          {TABS.map((t) => (
            <button
              key={t.id}
              type="button"
              className={t === tab ? "is-active" : undefined}
              onClick={() => selectTab(t)}
            >
              <t.icon aria-hidden />
              {t.label}
            </button>
          ))}
        </nav>
      </aside>

      <main className="settings-main">
        <header className="settings-header" data-tauri-drag-region>
          <h1 data-tauri-drag-region>{tab.label}</h1>
          {(onClose || inTauri) && (
            <div className="settings-window-controls">
              {!onClose && (
                <button type="button" aria-label="最小化" onClick={() => void getCurrentWindow().minimize()}>
                  <Minus />
                </button>
              )}
              <button type="button" aria-label="關閉" onClick={onClose ?? (() => void getCurrentWindow().close())}>
                <X />
              </button>
            </div>
          )}
        </header>

        <div className="settings-scroll">
          {tab.id === "general" && <GeneralPage {...settings} stations={stations} />}
          {tab.id === "alerts" && <AlertsPage {...settings} />}
          {tab.id === "sound" && <SoundPage {...settings} />}
          {tab.id === "about" && (
            <AboutPage
              {...settings}
              version={version}
              confirmReset={confirmReset}
              onConfirmReset={setConfirmReset}
              onReset={() => void reset()}
            />
          )}
        </div>

        {status && (
          <div className="settings-toast" role="status">
            {status}
          </div>
        )}
      </main>
    </div>
  );
}

/**
 * The settings page over the map, for the web. Esc or a click outside closes
 * it. Portalled to <body>: under the nav bar it would stay within the bar's
 * stacking context, below the map's other overlays.
 */
export function SettingsModal({ onClose }: { onClose: () => void }) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return createPortal(
    <div
      className="settings-modal"
      role="dialog"
      aria-modal="true"
      aria-label="設定"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <SettingsApp onClose={onClose} />
    </div>,
    document.body,
  );
}
