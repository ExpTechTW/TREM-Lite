/** 寫下一行日誌：存進 localStorage（logStore.ts），另外印到 console。 */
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
 * 一行的開頭 `[HH:MM:SS.mmm][LEVEL][模組]:`；接上 ` 訊息\n` 就是整行，與桌面版
 * 寫出來的一模一樣。
 */
function lineHead(t: number, level: Level, scope: string): string {
  const d = new Date(t);
  const time = `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${String(d.getMilliseconds()).padStart(3, "0")}`;
  return `[${time}][${level.toUpperCase()}][${scope}]:`;
}

export function writeLog(level: Level, scope: string, args: unknown[]): void {
  if (level === "trace" && !DEV) return;
  const head = lineHead(Date.now(), level, scope);
  if (level !== "trace") {
    let message = args.map(describe).join(" ");
    if (message.length > MAX_MESSAGE) {
      message = `${message.slice(0, MAX_MESSAGE)}…（截斷，原長 ${message.length} 字）`;
    }
    appendLine(`${head} ${message}\n`);
  }

  if (level === "error") rawConsole.error(head, ...args);
  else if (level === "warn") rawConsole.warn(head, ...args);
  else rawConsole.log(head, ...args);
}
