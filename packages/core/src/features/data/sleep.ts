/**
 * When the RTS stream sleeps: once the window has been hidden a moment, for
 * nobody sees the map then (liveStream.ts says what still arrives). Waking is
 * immediate: a window brought back by an earthquake needs its data now.
 */
import { inTauri } from "@/lib/env";
import { events } from "@/lib/events";
import { createLogger, fmtDur } from "@/lib/logger";
import { realNow } from "@/lib/ntp";
import { variable } from "@/lib/variable";

const log = createLogger("data");

/** How long the window stays hidden before the stream sleeps. */
const SLEEP_AFTER_MS = 3000;

let asleep = false;
let timer: ReturnType<typeof setTimeout> | null = null;

/** Whether the RTS stream is asleep: no frames until a station triggers. */
export function rtsAsleep(): boolean {
  return asleep;
}

/**
 * Follow the window: the main window on desktop (window.ts watches it), the
 * tab in a browser. `changed` puts the open stream to sleep or wakes it.
 */
export function watchSleep(changed: (asleep: boolean) => void): void {
  const setAsleep = (next: boolean) => {
    if (next === asleep) return;
    asleep = next;
    log.info(
      asleep
        ? "休眠模式生效：rts 只收有測站觸發的資料，eew／intensity／報告照常即時"
        : "視窗叫回：立即切回 live 模式",
    );
    // Frames stopped coming on purpose; the first live one is a moment away.
    if (!asleep) variable.cache.last_data_time = realNow();
    changed(asleep);
  };

  const setHidden = (hidden: boolean) => {
    const waiting = timer !== null;
    if (timer) clearTimeout(timer);
    timer = null;
    if (!hidden) {
      if (waiting) log.info(`視窗在 ${fmtDur(SLEEP_AFTER_MS)} 內又被叫回，不切休眠`);
      setAsleep(false);
      return;
    }
    if (!asleep) log.info(`視窗收起：${fmtDur(SLEEP_AFTER_MS)} 後切成休眠模式`);
    timer = setTimeout(() => {
      timer = null;
      setAsleep(true);
    }, SLEEP_AFTER_MS);
  };

  events.on("MainWindowHidden", setHidden);
  if (inTauri || typeof document === "undefined") return;
  document.addEventListener("visibilitychange", () => setHidden(document.hidden));
  setHidden(document.hidden);
  // Edge puts a tab left in the background to sleep, streams and all,
  // unless it holds a Web Lock:
  // https://techcommunity.microsoft.com/discussions/edgeinsiderannouncements/sleeping-tabs-faq/1705434
  // Shared, so every open tab holds it, and never released. (Chrome's
  // Memory Saver is not held off by one; there, pinning the tab is.)
  void navigator.locks
    ?.request("trem-live", { mode: "shared" }, () => new Promise<never>(() => {}))
    .catch(() => {}); // no Web Locks here (an insecure origin): the tab may sleep
}
