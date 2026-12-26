/**
 * 全域攔截，照 trem-monitor（src/lib/log.ts）：未捕捉的錯誤、資源載入失敗、沒人接
 * 的 promise rejection、console.error／warn，以及 React 的根錯誤。每個視窗（主視窗、
 * 設定、PiP）各自掛。這些都記在 `web` 底下，並且限流：同一則 5 秒內重複只記次數，
 * 每 10 秒最多 30 則。
 */
import { inTauri } from "@/lib/env";

import { startLogStore } from "./logStore";
import { describe, rawConsole, writeLog } from "./writeLog";

/** 限流：一個錯誤在每一幀重複丟時，不能把日誌和 IPC 洗爆。 */
const BURST = 30;
const WINDOW_MS = 10_000;
/** 同一則訊息在這段時間內重複出現，只記次數。 */
const REPEAT_MS = 5_000;

let windowStart = -Infinity;
let sentInWindow = 0;
let dropped = 0;
let last: { key: string; at: number; repeats: number } | null = null;
let repeatTimer: ReturnType<typeof setTimeout> | undefined;

type Caught = "info" | "warn" | "error";

/** 攔截到的東西都記在 `web` 底下，與各模組自己的日誌分開。 */
const put = (level: Caught, message: string) => writeLog(level, "web", [message]);

/** 把累積的重複次數寫出去。 */
function flushRepeats(): void {
  clearTimeout(repeatTimer);
  repeatTimer = undefined;
  if (last && last.repeats > 0) {
    put("info", `（上一則又重複了 ${last.repeats} 次）`);
    last.repeats = 0;
  }
}

/** 限流後寫下一則攔截到的訊息。 */
function caught(level: Caught, message: string): void {
  const now = performance.now();
  const key = `${level}|${message}`;
  if (last && last.key === key && now - last.at < REPEAT_MS) {
    last.repeats += 1;
    last.at = now;
    // 重複到一半就停的話，也要有人把次數記下來。
    repeatTimer ??= setTimeout(flushRepeats, REPEAT_MS);
    return;
  }
  flushRepeats();
  last = { key, at: now, repeats: 0 };

  if (now - windowStart >= WINDOW_MS) {
    if (dropped > 0) put("warn", `（限流：前 ${WINDOW_MS / 1000} 秒丟掉 ${dropped} 則）`);
    windowStart = now;
    sentInWindow = 0;
    dropped = 0;
  }
  if (sentInWindow >= BURST) {
    dropped += 1;
    return;
  }
  sentInWindow += 1;
  put(level, message);
}

/** 這個視窗是哪一個，給載入那行。 */
function windowName(): string {
  const page = location.pathname.split("/").pop() ?? "";
  if (page.startsWith("settings")) return "設定視窗";
  if (page.startsWith("pip")) return "PiP 視窗";
  if (page.startsWith("preview")) return "預覽頁";
  return "主視窗";
}

let installed = false;

/** 掛上全域攔截。logger 載入時就會呼叫，重複呼叫沒有作用。 */
export function installGlobalLogging(): void {
  if (installed || typeof window === "undefined") return;
  installed = true;

  // 執行期錯誤（事件在 window 上）與資源載入失敗（事件在元素上、不冒泡，要用 capture）
  window.addEventListener(
    "error",
    (event) => {
      const target = event.target;
      if (target instanceof Element) {
        const src = target.getAttribute("src") ?? target.getAttribute("href") ?? "";
        caught("error", `資源載入失敗：<${target.tagName.toLowerCase()}> ${src}`);
        return;
      }
      const where = event.filename ? `（${event.filename}:${event.lineno}:${event.colno}）` : "";
      caught("error", `未捕捉的錯誤${where}：${describe(event.error ?? event.message)}`);
    },
    true,
  );

  window.addEventListener("unhandledrejection", (event) => {
    caught("error", `沒人處理的 promise rejection：${describe(event.reason)}`);
  });

  // 既有的 console.error／warn（MapLibre 的警告、第三方套件的錯誤）也一起落地。
  for (const level of ["error", "warn"] as const) {
    const original = rawConsole[level];
    console[level] = (...args: unknown[]) => {
      original(...args);
      caught(level, args.map(describe).join(" "));
    };
  }

  writeLog("info", "app", [
    [
      `${windowName()}載入｜${inTauri ? "桌面版" : `網頁版 ${location.origin}${location.pathname}`}`,
      `視窗 ${innerWidth}×${innerHeight}，螢幕 ${screen.width}×${screen.height} @${devicePixelRatio}x`,
      `語系 ${navigator.language}，時區 ${Intl.DateTimeFormat().resolvedOptions().timeZone}`,
      navigator.onLine ? "連線中" : "離線",
      navigator.userAgent,
    ].join("｜"),
  ]);

  startLogStore(({ zipped, removed }) => {
    if (removed) writeLog("info", "logging", [`清掉 ${removed} 個小時份的舊日誌`]);
    if (zipped) writeLog("info", "logging", [`壓縮 ${zipped} 個已封存的日誌`]);
  });
}

/** React 元件層級，接在錯誤後面，看得出是哪個元件出錯。 */
const where = (info: { componentStack?: string }) => (info.componentStack ? `\n元件層級：${info.componentStack}` : "");

/**
 * React 19 的根錯誤回呼，交給每個視窗的 createRoot：畫面整個卸載、錯誤被
 * error boundary 接住、React 自動復原，日誌裡都看得到是哪個元件。
 */
export const reactRootErrorHandlers = {
  onUncaughtError(error: unknown, info: { componentStack?: string }) {
    rawConsole.error(error);
    caught("error", `React 未捕捉的錯誤，畫面已卸載：${describe(error)}${where(info)}`);
  },
  onCaughtError(error: unknown, info: { componentStack?: string }) {
    rawConsole.error(error);
    caught("error", `React error boundary 接到錯誤：${describe(error)}${where(info)}`);
  },
  onRecoverableError(error: unknown, info: { componentStack?: string }) {
    rawConsole.warn(error);
    caught("warn", `React 自動復原的錯誤：${describe(error)}${where(info)}`);
  },
};
