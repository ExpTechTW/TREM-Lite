/**
 * Main-window → PiP-window bridge. The PiP is a separate webview with its own JS
 * context, so it can't read `ui` directly; we emit the current EEW to it via a
 * Tauri event (replaces the old ipcRenderer 'update-pip').
 */
import { emit, listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";

import { getConfig } from "@/lib/config";
import { inTauri } from "@/lib/env";
import { events } from "@/lib/events";
import type { EewDisplay, RtsTriggerDisplay } from "@/lib/variable.ui";
import { ui } from "@/lib/variable.ui";
import { ensurePipWindow } from "@/features/window/windows";

let last = "";
/** The PiP window was shown and not hidden since: only then is there anything to hide. */
let shown = false;
let initialized = false;
let pipReady = false;
let publishRevision = 0;
let lastRenderedRevision = 0;
const readyWaiters = new Set<() => void>();
const renderWaiters = new Map<number, () => void>();

type PipContent =
  | { noEew: true }
  | ({ noEew: false } & EewDisplay)
  | { noEew: false; trigger: RtsTriggerDisplay };

export type PipPayload = PipContent & { revision?: number };

function currentPayload(): PipContent {
  return ui.currentEew
    ? { noEew: false, ...ui.currentEew }
    : ui.currentTrigger
      ? { noEew: false, trigger: ui.currentTrigger }
      : { noEew: true };
}

interface PublishedPipState {
  revision: number;
  noEew: boolean;
  serialized: string;
}

/** Picture-in-picture is on unless the user turned the setting off. A missing key stays on. */
export function isPipEnabled(): boolean {
  return getConfig()["check-box"]["show-pip"] !== false;
}

async function publish(force = false): Promise<PublishedPipState | null> {
  if (!inTauri) return null;
  const payload = currentPayload();
  const serialized = JSON.stringify(payload);
  if (!force && serialized === last) return null;
  last = serialized;
  const revision = ++publishRevision;
  await emit("update-pip-content", { ...payload, revision });
  // Content updates and window visibility are separate in the legacy app.
  // Receiving an EEW/RTS payload must not make PiP appear while the main window
  // is visible (or merely because replay advanced to another frame).
  if (payload.noEew) hidePip();
  return { revision, noEew: payload.noEew, serialized };
}

function waitForReady(timeoutMs = 2500): Promise<void> {
  if (pipReady) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const done = () => {
      clearTimeout(timeout);
      readyWaiters.delete(done);
      resolve();
    };
    const timeout = window.setTimeout(() => {
      readyWaiters.delete(done);
      reject(new Error("PiP did not become ready"));
    }, timeoutMs);
    readyWaiters.add(done);
  });
}

function waitForRendered(revision: number, timeoutMs = 2500): Promise<void> {
  if (lastRenderedRevision >= revision) return Promise.resolve();
  return new Promise((resolve, reject) => {
    const done = () => {
      clearTimeout(timeout);
      renderWaiters.delete(revision);
      resolve();
    };
    const timeout = window.setTimeout(() => {
      renderWaiters.delete(revision);
      reject(new Error("PiP content was not rendered"));
    }, timeoutMs);
    renderWaiters.set(revision, done);
  });
}

/** Whether currentPayload() would carry something, without building it. */
export function hasPipContent(): boolean {
  return !!(ui.currentEew || ui.currentTrigger);
}

/** Show PiP only after the window controller has approved the timing. */
export async function showPipForCurrentAlert(
  canShow?: () => Promise<boolean>,
): Promise<boolean> {
  if (!inTauri || !hasPipContent() || !isPipEnabled()) return false;
  try {
    await ensurePipWindow();
    if (!pipReady) await emit("pip-sync-request");
    await waitForReady();

    // Content can rotate or end while the hidden window is becoming ready.
    // Republish until the acknowledged DOM matches the current source state.
    // `rendered` is that match, made just now with nothing awaited since, so
    // its `noEew` is also whether there is anything to show at this moment.
    let rendered: PublishedPipState | null = null;
    for (let attempt = 0; attempt < 3 && !rendered; attempt++) {
      const current = await publish(true);
      if (!current) break;
      await waitForRendered(current.revision);
      if (current.serialized === JSON.stringify(currentPayload())) rendered = current;
    }
    if (!rendered || rendered.noEew) {
      hidePip();
      return false;
    }
    if (canShow && !(await canShow())) {
      hidePip();
      return false;
    }
    // The toggle can flip while this handshake is in flight.
    if (!isPipEnabled()) {
      hidePip();
      return false;
    }
    await invoke("pip_show");
    shown = true;
    if (!isPipEnabled()) {
      hidePip();
      return false;
    }
    return true;
  } catch {
    return false;
  }
}

/**
 * Hide the PiP window, if it is showing. The main window's visibility check
 * calls this every 500 ms; `pip_hide` runs on the main thread, so it is only
 * sent when there is a window up to hide.
 */
export function hidePip(): void {
  if (!inTauri || !shown) return;
  shown = false;
  void invoke("pip_hide").catch(() => {});
}

export function initPipBridge(): void {
  if (initialized) return;
  initialized = true;
  if (!inTauri) return;
  // Register the handshake before creating the hidden webview. PiP emits
  // `pip-ready` only after its content listener is active, preventing the first
  // state from being lost during webview startup.
  void Promise.all([
    listen("pip-ready", () => {
      pipReady = true;
      readyWaiters.forEach((resolve) => resolve());
      void publish(true);
    }),
    listen<{ revision: number }>("pip-rendered", (event) => {
      lastRenderedRevision = Math.max(lastRenderedRevision, event.payload.revision);
      for (const [revision, resolve] of renderWaiters) {
        if (revision <= lastRenderedRevision) resolve();
      }
    }),
  ])
    .then(async () => {
      // A user who turned PiP off should not get the window at startup.
      // Showing later creates it (see showPipForCurrentAlert).
      if (!isPipEnabled()) return;
      await ensurePipWindow();
      await emit("pip-sync-request");
    })
    .catch(() => {});
  // What PiP shows (ui.currentEew / currentTrigger) changes only where
  // EewDisplayUpdate is emitted; publishing then replaces a 500 ms poll.
  events.on("EewDisplayUpdate", () => void publish());
}
