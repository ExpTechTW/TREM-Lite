/**
 * Native window attention controller. This is the Tauri counterpart of
 * archive/legacy/src/js/index/core/window.js: alert events respect the same four
 * settings and bring the main window back to the foreground. PiP, which
 * stands in for that window while it is hidden, has its own toggle.
 */
import { invoke } from "@tauri-apps/api/core";

import { getConfig, onConfigUpdated } from "@/lib/config";
import { inTauri } from "@/lib/env";
import { events, type TremEvents } from "@/lib/events";
import { hasPipContent, hidePip, isPipEnabled, showPipForCurrentAlert } from "@/features/pip/pipBridge";

/**
 * Every event the main window can be brought forward for: the setting that
 * allows it (null: always, as legacy did for tsunami), whether it is critical,
 * and whether PiP may stand in while the window is hidden.
 *
 * Each also hides the settings window — whatever the four settings say, since
 * what is on the map then matters more than the page on top of it. It reopens
 * from the nav bar.
 */
const ATTENTION: [event: keyof TremEvents, setting: string | null, critical: boolean, pip: boolean][] = [
  ["EewRelease", "show-window-eew", true, true],
  ["EewAlert", "show-window-eew", true, true],
  ["EewNewAreaAlert", "show-window-eew", true, true],
  ["RtsPga2", "show-window-detect", true, false],
  ["RtsPga1", "show-window-detect", false, false],
  ["RtsShindo2", "show-window-detect", true, true],
  ["RtsShindo1", "show-window-detect", false, true],
  ["RtsShindo0", "show-window-detect", false, true],
  ["ReportRelease", "show-window-report", false, false],
  ["IntensityRelease", "show-window-rts-intensity", true, false],
  ["LpgmRelease", "show-window-rts-intensity", true, false],
  ["TsunamiRelease", null, true, true],
];

let initialized = false;
let checkingVisibility = false;
let mainUnavailable = false;

/** Whether the main window is hidden or minimised, as last checked. */
export function isMainHidden(): boolean {
  return mainUnavailable;
}

function hideSettings(): void {
  void invoke("window_hide", { label: "settings" }).catch(() => {});
}

function focusMain(critical: boolean): void {
  void invoke("window_request_attention", { critical }).catch(() => {});
  void invoke("window_focus").catch(() => {});
}

async function isMainUnavailable(): Promise<boolean> {
  const [visible, minimized] = await invoke<[boolean, boolean]>("window_state", { label: "main" });
  return !visible || minimized;
}

/**
 * Legacy shows PiP as a substitute only while the main window is hidden or
 * minimized. The async visibility read also lets the originating EEW/RTS
 * handler finish updating PiP content before it is displayed. With PiP turned
 * off, showPipForCurrentAlert declines and this falls through to the main window.
 */
function surfaceAlert(critical: boolean, pipEligible: boolean): void {
  void (async () => {
    try {
      if (pipEligible && (await isMainUnavailable())) {
        if (await showPipForCurrentAlert(isMainUnavailable)) return;
      }
    } catch {
      // Fall through to the normal attention path if native state is unavailable.
    }
    hidePip();
    focusMain(critical);
  })();
}

async function syncVisibilityTransition(): Promise<void> {
  if (checkingVisibility) return;
  checkingVisibility = true;
  try {
    const unavailable = await isMainUnavailable();
    if (unavailable !== mainUnavailable) events.emit("MainWindowHidden", unavailable);
    if (!unavailable) {
      mainUnavailable = false;
      // Enforce the invariant, not only the transition: a delayed handshake or
      // another caller must never leave PiP beside a visible main window.
      hidePip();
      return;
    }
    if (mainUnavailable) return;
    mainUnavailable = true;
    if (hasPipContent()) await showPipForCurrentAlert(isMainUnavailable);
  } catch {
    // A transient native query failure is retried by the next interval.
  } finally {
    checkingVisibility = false;
  }
}

/** Bring the window forward for alerts, and follow whether it is hidden. Desktop only. */
export function initWindowControl(): void {
  if (initialized) return;
  initialized = true;
  if (!inTauri) return;

  for (const [event, setting, critical, pip] of ATTENTION) {
    events.on(event, () => {
      if (!setting || getConfig()["check-box"][setting]) surfaceAlert(critical, pip);
    });
    events.on(event, hideSettings);
  }

  void isMainUnavailable()
    .then((unavailable) => {
      mainUnavailable = unavailable;
      // Started to the tray (`--start`): the stream sleeps from the outset.
      if (unavailable) events.emit("MainWindowHidden", true);
    })
    .catch(() => {});
  window.setInterval(() => void syncVisibilityTransition(), 500);

  // Read at show time. Off hides a window that is already up; on again
  // restores one when the main window is still hidden and an alert remains.
  let pipOn = isPipEnabled();
  void onConfigUpdated(() => {
    const next = isPipEnabled();
    if (next === pipOn) return;
    pipOn = next;
    if (!next) hidePip();
    else if (mainUnavailable && hasPipContent()) void showPipForCurrentAlert(isMainUnavailable);
  });
}
