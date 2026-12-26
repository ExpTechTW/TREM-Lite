/**
 * 寫下一行日誌：桌面版送到 Rust（src-tauri/src/logging），網頁版存進 localStorage
 * （logStore.ts），開發時與網頁版另外印到 console。
 */
import { invoke } from "@tauri-apps/api/core";

import { inTauri } from "@/lib/env";

import { appendLine } from "./logStore";

export type Level = "trace" | "debug" | "info" | "warn" | "error";

const DEV = import.meta.env.DEV;

/** 一行最多幾個字（同 trem-monitor）：誤把整份測站表丟進日誌時，不該一次寫進幾百 KB。 */
const MAX_MESSAGE = 8_000;

/** 原本的 console：這個模組自己印的，不能繞回攔截再記一次。 */
export const rawConsole = {
  log: console.log.bind(console),
  warn: console.warn.bind(console),
  error: console.error.bind(console),
};

/** 任何東西 → 一段看得懂的文字；Error 帶上 stack 與 cause。 */
export function describe(value: unknown): string {
  if (value instanceof Error) {
    const head = `${value.name}: ${value.message}`;
    const stack = value.stack ?? "";
    // Chromium 的 stack 第一行就是 "Name: message"，WebKit（macOS）的只有呼叫鏈。
    const body = stack.startsWith(head) ? stack : `${head}${stack ? `\n${stack}` : ""}`;
    return value.cause === undefined ? body : `${body}\n原因：${describe(value.cause)}`;
  }
  if (typeof value === "string") return value;
  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
}

export const pad = (n: number) => String(n).padStart(2, "0");

/**
 * 一行的開頭 `[HH:MM:SS.mmm][LEVEL][模組]:`；接上 ` 訊息\n` 就是整行，與 Rust 端
 * 寫出來的一模一樣。
 */
function lineHead(t: number, level: Level, scope: string): string {
  const d = new Date(t);
  const time = `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${String(d.getMilliseconds()).padStart(3, "0")}`;
  return `[${time}][${level.toUpperCase()}][${scope}]:`;
}

/** 送往 Rust 的一行：時間、等級、模組、訊息（欄位名縮短，因為每行都要送）。 */
interface WireLine {
  t: number;
  l: Level;
  s: string;
  m: string;
}

let pending: WireLine[] = [];

function send(): void {
  const lines = pending;
  pending = [];
  void invoke("log_write", { lines }).catch(() => {
    /* 寫不進去也不能讓日誌自己變成錯誤來源 */
  });
}

export function writeLog(level: Level, scope: string, args: unknown[]): void {
  const t = Date.now();
  // 網頁版寫下的每一行也都印到 console，開頭排一次兩邊共用；桌面版的正式版
  // 兩者都不用（Rust 自己排版），不排。
  const toConsole = DEV || (!inTauri && level !== "trace");
  const head = toConsole ? lineHead(t, level, scope) : "";
  if (level !== "trace") {
    let message = args.map(describe).join(" ");
    if (message.length > MAX_MESSAGE) {
      message = `${message.slice(0, MAX_MESSAGE)}…（截斷，原長 ${message.length} 字）`;
    }
    if (inTauri) {
      // 同一個工作階段裡的行合成一次 IPC；用 microtask 而不是計時器，隱藏的
      // 視窗裡也不會被延後。
      if (!pending.length) queueMicrotask(send);
      pending.push({ t, l: level, s: scope, m: message });
    } else {
      appendLine(`${head} ${message}\n`);
    }
  }

  if (toConsole) {
    if (level === "error") rawConsole.error(head, ...args);
    else if (level === "warn") rawConsole.warn(head, ...args);
    else rawConsole.log(head, ...args);
  }
}
